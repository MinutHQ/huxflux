use std::{
    fs::{DirBuilder, File, OpenOptions},
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Context;
use huxflux_access::{add_client, authenticate_client};
use huxflux_policy::Caller;
use huxflux_store::Store;
use tokio::{
    io::AsyncWriteExt,
    time::{Instant, sleep},
};

/// A program that a killed hub was just starting can keep its lock for a few milliseconds.
const LEFTOVER: Duration = Duration::from_millis(500);

/// Holds the token that programs of the same user on this computer use.
pub fn local_token_file(home: &Path) -> PathBuf {
    home.join("local-token")
}

/// Says where the hub of this folder listens, for programs on this computer. It is there only while the hub runs, or
/// after one that was killed.
pub fn address_file(home: &Path) -> PathBuf {
    home.join("address")
}

pub(crate) async fn tell_address(home: &Path, mut at: SocketAddr) -> anyhow::Result<()> {
    // A hub that listens everywhere has no address that a program could open.
    match at.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => at.set_ip(Ipv4Addr::LOCALHOST.into()),
        IpAddr::V6(ip) if ip.is_unspecified() => at.set_ip(Ipv6Addr::LOCALHOST.into()),
        _ => {}
    }
    write_secret(&address_file(home), format!("http://{at}").as_bytes()).await
}

/// Creates the hub's folder and makes sure that no other hub uses it. Keep the file open.
pub(crate) async fn claim(home: &Path) -> anyhow::Result<File> {
    let mut folder = DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.create(home).with_context(|| format!("create {}", home.display()))?;
    let lock = OpenOptions::new().create(true).truncate(false).write(true).open(home.join("hub.lock"))?;
    let last = Instant::now() + LEFTOVER;
    while lock.try_lock().is_err() && Instant::now() < last {
        sleep(Duration::from_millis(5)).await;
    }
    lock.try_lock().with_context(|| format!("another hub is using {}", home.display()))?;
    Ok(lock)
}

/// Without this, nobody could create the first pairing code.
pub(crate) async fn allow_this_computer(store: &Store, home: &Path) -> anyhow::Result<()> {
    let path = local_token_file(home);
    let token = match tokio::fs::read_to_string(&path).await {
        Ok(token) => token,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let known = store.read(move |connection| authenticate_client(connection, token.trim())).await;
    if known.is_ok() {
        return Ok(());
    }
    let added = store.write(|tx| add_client(tx, Caller::User, "This computer")).await;
    let (_, token) = added.map_err(|error| anyhow::anyhow!("{error}"))?;
    write_secret(&path, token.as_bytes()).await
}

/// A key of the hub, made the first time and then kept.
pub(crate) async fn key(
    home: &Path,
    name: &str,
    generate: impl FnOnce() -> huxflux_kernel::Result<Vec<u8>>,
) -> anyhow::Result<Vec<u8>> {
    let path = home.join(name);
    match tokio::fs::read(&path).await {
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        read => return read.with_context(|| format!("read {}", path.display())),
    }
    let key = generate().map_err(|error| anyhow::anyhow!("{error}"))?;
    write_secret(&path, &key).await?;
    Ok(key)
}

/// Only this user can read it, and it is there only once it is complete.
async fn write_secret(path: &Path, content: &[u8]) -> anyhow::Result<()> {
    let mut options = tokio::fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    let new = path.with_extension("new");
    let mut file = options.open(&new).await.with_context(|| format!("write {}", new.display()))?;
    file.write_all(content).await?;
    file.sync_all().await?;
    tokio::fs::rename(&new, path).await.with_context(|| format!("write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncReadExt;

    use super::*;

    #[tokio::test]
    async fn a_lock_that_outlives_its_hub_for_a_moment_is_waited_for() {
        let home = tempfile::tempdir().unwrap();
        let earlier = claim(home.path()).await.unwrap();
        let (next, ()) = tokio::join!(claim(home.path()), async {
            sleep(Duration::from_millis(30)).await;
            drop(earlier);
        });
        let _hub = next.unwrap();
        let error = claim(home.path()).await.unwrap_err();
        assert!(error.to_string().contains("another hub"), "{error}");
    }

    #[tokio::test]
    async fn the_address_can_be_opened_on_this_computer() {
        let home = tempfile::tempdir().unwrap();
        for (listens, told) in [
            ("127.0.0.1:4380", "http://127.0.0.1:4380"),
            ("0.0.0.0:5000", "http://127.0.0.1:5000"),
            ("[::]:5000", "http://[::1]:5000"),
            ("192.168.1.5:80", "http://192.168.1.5:80"),
        ] {
            tell_address(home.path(), listens.parse().unwrap()).await.unwrap();
            assert_eq!(tokio::fs::read_to_string(address_file(home.path())).await.unwrap(), told);
        }
    }

    /// An app that starts together with its hub reads the file as soon as it is there.
    #[tokio::test]
    async fn nobody_reads_half_a_secret() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("secret");
        write_secret(&path, b"earlier").await.unwrap();
        let reader = tokio::fs::File::open(&path).await.unwrap();
        write_secret(&path, b"new").await.unwrap();
        let mut read = String::new();
        { reader }.read_to_string(&mut read).await.unwrap();
        let now = tokio::fs::read(&path).await.unwrap();
        assert_eq!((read.as_str(), now.as_slice()), ("earlier", &b"new"[..]));
        let mut left = tokio::fs::read_dir(home.path()).await.unwrap();
        assert_eq!(left.next_entry().await.unwrap().unwrap().path(), path);
        assert!(left.next_entry().await.unwrap().is_none(), "nothing is left over");
    }
}

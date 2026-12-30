use std::{
    fs::{DirBuilder, File, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::Context;
use huxflux_access::{add_client, authenticate_client};
use huxflux_policy::Caller;
use huxflux_store::Store;
use tokio::io::AsyncWriteExt;

/// Holds the token that programs of the same user on this computer use.
pub fn local_token_file(home: &Path) -> PathBuf {
    home.join("local-token")
}

/// Creates the hub's folder and makes sure that no other hub uses it. Keep the file open.
pub(crate) fn claim(home: &Path) -> anyhow::Result<File> {
    let mut folder = DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.create(home).with_context(|| format!("create {}", home.display()))?;
    let lock = OpenOptions::new().create(true).truncate(false).write(true).open(home.join("hub.lock"))?;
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
    let mut options = tokio::fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&path).await.with_context(|| format!("write {}", path.display()))?;
    file.write_all(token.as_bytes()).await?;
    file.sync_all().await?;
    Ok(())
}

//! Files of the SDK on the disk. Each is encrypted, so a lost device gives nothing away, and a damaged one is noticed.

#![expect(clippy::disallowed_methods, reason = "runs on threads for blocking work")]

use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use huxflux_kernel::FileHash;

use crate::{
    sdk_problem::{Problem, Result},
    sdk_work::blocking,
};

/// What nobody has opened for so long isn't needed offline.
const OLDEST: Duration = Duration::from_hours(24 * 60);
const MOST_BYTES: u64 = 200 * 1024 * 1024;
const UNFINISHED: &str = "new";

/// A folder whose files only this app can read.
#[derive(Clone)]
pub(crate) struct Sealed {
    folder: PathBuf,
    key: Arc<RandomizedNonceKey>,
    /// Locked while it writes.
    has_ended: Arc<Mutex<bool>>,
}

impl Sealed {
    pub(crate) fn new(folder: PathBuf, key: &[u8]) -> Result<Self> {
        let key = RandomizedNonceKey::new(&AES_256_GCM, key).map_err(Problem::internal)?;
        Ok(Self { folder, key: Arc::new(key), has_ended: Arc::default() })
    }

    /// Any text can be a name. It can't be read from the file.
    fn place(&self, name: &str) -> PathBuf {
        self.folder.join(FileHash::of(name.as_bytes()).to_string())
    }

    /// Either the whole new content is there afterwards, or the one before.
    pub(crate) async fn write(&self, name: String, mut content: Vec<u8>) -> Result<()> {
        let this = self.clone();
        blocking(move || {
            let (place, about) = (this.place(&name), Aad::from(name.as_bytes()));
            let nonce = this.key.seal_in_place_append_tag(about, &mut content).map_err(Problem::internal)?;
            let has_ended = this.has_ended.lock().unwrap_or_else(PoisonError::into_inner);
            if *has_ended {
                return Ok(());
            }
            let parts = [nonce.as_ref().as_slice(), &content];
            replace(&place, &parts)
                .inspect_err(|_| drop(fs::remove_file(place.with_extension(UNFINISHED))))
                .map_err(Problem::storage)
        })
        .await
    }

    /// `None` if there is none that can be read. A damaged one is deleted.
    pub(crate) async fn read(&self, name: String) -> Option<Vec<u8>> {
        let this = self.clone();
        let read = blocking(move || {
            let place = this.place(&name);
            let Ok(sealed) = fs::read(&place) else { return Ok(None) };
            let content = this.open(&name, sealed);
            if content.is_none() {
                tracing::warn!("a file of the local copy was damaged, and is deleted");
                drop(fs::remove_file(place));
            }
            Ok(content)
        });
        read.await.ok().flatten()
    }

    fn open(&self, name: &str, mut sealed: Vec<u8>) -> Option<Vec<u8>> {
        let nonce: [u8; NONCE_LEN] = *sealed.first_chunk()?;
        let (nonce, about) = (Nonce::assume_unique_for_key(nonce), Aad::from(name.as_bytes()));
        let content = sealed.get_mut(NONCE_LEN..)?;
        let length = self.key.open_in_place(nonce, about, content).ok()?.len();
        sealed.drain(..NONCE_LEN);
        sealed.truncate(length);
        Some(sealed)
    }

    /// Afterwards nothing is written any more, so the folder can be deleted or used by another one.
    pub(crate) async fn end(&self) {
        let this = self.clone();
        let end = move || {
            *this.has_ended.lock().unwrap_or_else(PoisonError::into_inner) = true;
            Ok(())
        };
        drop(blocking(end).await);
    }

    /// Deletes what is old, and the oldest of too many.
    pub(crate) async fn tidy(&self) {
        let folder = self.folder.clone();
        drop(blocking(move || tidy(&folder).map_err(Problem::storage)).await);
    }
}

fn replace(place: &Path, parts: &[&[u8]]) -> std::io::Result<()> {
    let unfinished = place.with_extension(UNFINISHED);
    let mut file = match File::create(&unfinished) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            fs::create_dir_all(place.parent().unwrap_or(place))?;
            File::create(&unfinished)?
        }
        file => file?,
    };
    for part in parts {
        file.write_all(part)?;
    }
    // Otherwise it could be empty after the battery has run out.
    file.sync_data()?;
    fs::rename(unfinished, place)
}

fn tidy(folder: &Path) -> std::io::Result<()> {
    let mut files = Vec::new();
    for file in fs::read_dir(folder)? {
        let file = file?;
        let about = file.metadata()?;
        files.push((about.modified()?, about.len(), file.path()));
    }
    files.sort_by(|one, other| other.cmp(one));
    let (mut total, now) = (0, SystemTime::now());
    for (written, length, path) in files {
        total += length;
        // A time in the future is from a clock that was wrong.
        let is_old = now.duration_since(written).is_ok_and(|age| age > OLDEST);
        if is_old || total > MOST_BYTES || path.extension().is_some_and(|end| end == UNFINISHED) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

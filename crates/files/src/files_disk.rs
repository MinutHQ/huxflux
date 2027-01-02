//! Files on disk. A complete one only appears and disappears in a write to the database, so the two agree.

#![expect(clippy::disallowed_methods, reason = "the blocking calls run on the database's own thread")]

use std::{
    collections::HashSet,
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::Context;
use huxflux_kernel::{Error, FileHash, FileHasher, Result};
use tempfile::{NamedTempFile, TempPath};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
};

use crate::{
    files_model::{Limits, StoredFile, Who},
    files_pictures::{START, look},
};

const CHUNK: usize = 256 * 1024;

/// The hub's file storage. Copies share one state.
#[derive(Clone, Debug)]
pub struct Files {
    folder: Arc<Path>,
    pub(crate) limits: Limits,
    busy: Arc<Mutex<HashSet<PathBuf>>>,
}

/// An upload that is being changed. Only one request can do that at a time.
pub(crate) struct Unfinished {
    path: PathBuf,
    busy: Arc<Mutex<HashSet<PathBuf>>>,
}

/// A whole file that one request brings. Dropping it removes it.
pub(crate) struct Arriving {
    file: fs::File,
    path: TempPath,
    hash: FileHasher,
    size: u64,
    start: Start,
}

/// What has to be read to know what kind of file it is.
#[derive(Default)]
struct Start(Vec<u8>);

impl Start {
    fn add(&mut self, content: &[u8]) {
        let missing = START.saturating_sub(self.0.len());
        self.0.extend_from_slice(content.get(..missing).unwrap_or(content));
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.path);
    }
}

impl Files {
    /// Blocks for a moment, so call it at the start.
    pub fn open(folder: &Path, limits: Limits) -> anyhow::Result<Self> {
        let files = Self { folder: folder.into(), limits, busy: Arc::default() };
        // What `write` was working on when the hub stopped.
        let halves = files.unfinished().join("halves");
        ignore_missing(std::fs::remove_dir_all(&halves)).context("clean the folder for files")?;
        std::fs::create_dir_all(halves).context("create the folder for files")?;
        Ok(files)
    }

    /// The most bytes that one file may have.
    pub fn largest(&self) -> u64 {
        self.limits.max_file
    }

    fn unfinished(&self) -> PathBuf {
        self.folder.join("unfinished")
    }

    pub(crate) fn path(&self, hash: FileHash) -> PathBuf {
        self.folder.join(hash.to_string())
    }

    /// `None` while another request works on it.
    pub(crate) fn claim(&self, hash: &str, who: &str) -> Option<Unfinished> {
        let path = self.unfinished().join(format!("{hash}-{who}"));
        let is_free = self.busy.lock().unwrap_or_else(PoisonError::into_inner).insert(path.clone());
        is_free.then(|| Unfinished { path, busy: Arc::clone(&self.busy) })
    }

    pub(crate) fn claim_upload(&self, hash: FileHash, who: Who) -> Result<Unfinished> {
        self.claim(&hash.to_string(), &who.to_string())
            .ok_or_else(|| Error::conflict("upload_busy", "Another request is sending this file."))
    }

    /// The hashes of all complete files, and the hash and owner of all others.
    pub(crate) async fn all(&self) -> io::Result<(Vec<FileHash>, Vec<(String, String)>)> {
        let hashes = names(&self.folder).await?.iter().filter_map(|name| name.parse().ok()).collect();
        let unfinished = names(&self.unfinished()).await?;
        let split = |name: &String| name.split_once('-').map(|(hash, who)| (hash.into(), who.into()));
        Ok((hashes, unfinished.iter().filter_map(split).collect()))
    }

    /// Call it in a write to the database.
    pub(crate) fn write(&self, hash: FileHash, content: &[u8]) -> io::Result<()> {
        let mut file = NamedTempFile::new_in(self.unfinished().join("halves"))?;
        file.write_all(content)?;
        file.as_file().sync_data()?;
        file.persist(self.path(hash))?;
        Ok(())
    }

    /// Call it in a write to the database.
    pub(crate) fn arriving(&self) -> io::Result<Arriving> {
        let (file, path) = NamedTempFile::new_in(self.unfinished().join("halves"))?.into_parts();
        let (hash, file) = (FileHasher::default(), fs::File::from_std(file));
        Ok(Arriving { file, path, hash, size: 0, start: Start::default() })
    }

    /// Call it in a write to the database.
    pub(crate) fn keep(&self, path: TempPath, hash: FileHash) -> io::Result<()> {
        Ok(path.persist(self.path(hash))?)
    }

    /// The start of a file, for the hub itself. Call it in a write to the database.
    pub fn start_of(&self, hash: FileHash, most: u64) -> io::Result<Vec<u8>> {
        let mut content = Vec::new();
        std::fs::File::open(self.path(hash))?.take(most).read_to_end(&mut content)?;
        Ok(content)
    }

    /// Call it in a write to the database.
    pub(crate) fn remove(&self, hash: FileHash) -> io::Result<()> {
        ignore_missing(std::fs::remove_file(self.path(hash)))
    }
}

impl Arriving {
    pub(crate) async fn add(&mut self, content: &[u8]) -> io::Result<()> {
        self.start.add(content);
        self.hash.update(content);
        self.size += content.len() as u64;
        self.file.write_all(content).await
    }

    pub(crate) async fn finish(mut self) -> io::Result<(StoredFile, TempPath)> {
        self.file.flush().await?;
        self.file.sync_data().await?;
        let (media_type, pixels) = look(&self.start.0);
        let file = StoredFile { hash: self.hash.finish(), size: self.size, media_type, pixels };
        Ok((file, self.path))
    }
}

impl Unfinished {
    pub(crate) async fn received(&self) -> io::Result<u64> {
        match fs::metadata(&self.path).await {
            Ok(file) => Ok(file.len()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
            Err(error) => Err(error),
        }
    }

    pub(crate) async fn add(&self, content: &[u8]) -> io::Result<()> {
        let mut file = fs::OpenOptions::new().append(true).create(true).open(&self.path).await?;
        file.write_all(content).await?;
        file.flush().await
    }

    /// Reads all of it, because the parts can be from before a restart.
    pub(crate) async fn check(&self) -> io::Result<StoredFile> {
        // An empty file has no parts.
        let mut file = fs::OpenOptions::new().read(true).append(true).create(true).open(&self.path).await?;
        file.sync_data().await?;
        let (mut hash, mut size, mut start) = (FileHasher::default(), 0, Start::default());
        let mut buffer = vec![0; CHUNK];
        loop {
            let read = file.read(&mut buffer).await?;
            let chunk = buffer.get(..read).unwrap_or_default();
            if chunk.is_empty() {
                let (media_type, pixels) = look(&start.0);
                return Ok(StoredFile { hash: hash.finish(), size, media_type, pixels });
            }
            start.add(chunk);
            hash.update(chunk);
            size += chunk.len() as u64;
        }
    }

    pub(crate) async fn discard(&self) -> io::Result<()> {
        ignore_missing(fs::remove_file(&self.path).await)
    }

    /// Call it in a write to the database.
    pub(crate) fn remove(&self) -> io::Result<()> {
        ignore_missing(std::fs::remove_file(&self.path))
    }

    /// Call it in a write to the database.
    pub(crate) fn complete(&self, files: &Files, hash: FileHash) -> io::Result<()> {
        std::fs::rename(&self.path, files.path(hash))
    }
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    result.or_else(|error| if error.kind() == ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

async fn names(folder: &Path) -> io::Result<Vec<String>> {
    let mut entries = fs::read_dir(folder).await?;
    let mut names = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        names.extend(entry.file_name().into_string());
    }
    Ok(names)
}

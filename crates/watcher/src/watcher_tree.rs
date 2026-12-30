//! All files below one folder, without the ignored ones.

use std::{
    collections::{BTreeSet, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use huxflux_kernel::{Error, Result};
use tokio::{sync::Notify, task::spawn_blocking};

use crate::{
    Watcher,
    watcher_folders::{Interest, Os, cannot_watch, lock},
};

/// With more changed paths than this, reading everything is quicker.
const MOST_PATHS: usize = 1000;

/// Paths are from the top, with `/` between folders.
#[async_trait]
pub trait Ignore: Send + Sync {
    /// Which of these folders don't matter, with all that is in them.
    async fn ignored(&self, folders: &[String]) -> Result<Vec<String>>;
}

/// What needs a watch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Every folder by itself. Ignored folders cost nothing.
    Folders,
    /// One for the whole tree. Changes in ignored folders are dropped when they arrive.
    /// Not for Linux, which misses changes made just after a folder moved.
    Whole,
}

impl Reach {
    /// What this OS does best.
    pub const fn best() -> Self {
        if cfg!(target_os = "linux") { Self::Folders } else { Self::Whole }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    /// Files and folders. All that is in a folder may have changed.
    Paths(BTreeSet<String>),
    Everything,
}

/// A watch on all files below a folder, until it is dropped.
pub struct Tree {
    os: Arc<Os>,
    id: u64,
    top: PathBuf,
    reach: Reach,
    ignore: Arc<dyn Ignore>,
    seen: Arc<Seen>,
    /// The folders with a watch, from the top.
    folders: HashSet<String>,
    /// Folders that `ignore` was asked about. Only for `Reach::Whole`.
    asked: HashSet<String>,
}

/// Filled by the OS and emptied by `Tree::take`.
pub(crate) struct Seen {
    top: PathBuf,
    changed: Notify,
    notes: Mutex<Notes>,
}

#[derive(Default)]
struct Notes {
    paths: BTreeSet<String>,
    everything: bool,
    ignored: HashSet<String>,
}

impl Notes {
    fn is_ignored(&self, path: &str) -> bool {
        self.ignored.contains(path) || above(path).any(|folder| self.ignored.contains(folder))
    }
}

impl Seen {
    /// `None` if the OS lost track.
    pub(crate) fn note(&self, paths: Option<&[PathBuf]>) {
        let mut notes = lock(&self.notes);
        let mut is_new = paths.is_none();
        notes.everything |= paths.is_none();
        for path in paths.unwrap_or_default() {
            let Some(path) = from_top(&self.top, path) else { continue };
            if notes.is_ignored(&path) {
                continue;
            }
            is_new = true;
            notes.everything |= path.is_empty() || notes.paths.len() >= MOST_PATHS;
            if !notes.everything {
                notes.paths.insert(path);
            }
        }
        drop(notes);
        if is_new {
            self.changed.notify_one();
        }
    }
}

fn from_top(top: &Path, path: &Path) -> Option<String> {
    let parts: Vec<_> =
        path.strip_prefix(top).ok()?.components().map(|part| part.as_os_str().to_string_lossy()).collect();
    Some(parts.join("/"))
}

/// The folders that a path is in, without the top.
fn above(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').filter_map(|(end, _)| path.get(..end))
}

fn is_in(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Watcher {
    /// Every change from here on is noticed. Read the files after this.
    pub async fn tree(&self, top: &Path, reach: Reach, ignore: Arc<dyn Ignore>) -> Result<Tree> {
        let os = self.os()?;
        let top = tokio::fs::canonicalize(top).await.map_err(|_| missing(top))?;
        let seen =
            Arc::new(Seen { top: top.clone(), changed: Notify::new(), notes: Mutex::new(Notes::default()) });
        let id = os.begin(Interest::Tree(Arc::clone(&seen)));
        let (folders, asked) = (HashSet::new(), HashSet::new());
        let mut tree = Tree { os, id, top, reach, ignore, seen, folders, asked };
        tree.start_over().await?;
        Ok(tree)
    }
}

impl Tree {
    /// Returns at once if something changed since the last `take`.
    pub async fn changed(&self) {
        self.seen.changed.notified().await;
    }

    /// What changed since the last time. New folders are watched when this returns, so read them after it.
    pub async fn take(&mut self) -> Result<Changed> {
        let (paths, everything) = {
            let mut notes = lock(&self.seen.notes);
            (std::mem::take(&mut notes.paths), std::mem::take(&mut notes.everything))
        };
        let done = if everything { self.start_over().await } else { self.enter(&paths).await };
        if let Err(error) = done {
            lock(&self.seen.notes).everything = true;
            return Err(error);
        }
        if everything {
            return Ok(Changed::Everything);
        }
        let notes = lock(&self.seen.notes);
        Ok(Changed::Paths(paths.into_iter().filter(|path| !notes.is_ignored(path)).collect()))
    }

    /// For when the rules changed: asks again about every folder.
    pub async fn start_over(&mut self) -> Result<()> {
        lock(&self.seen.notes).ignored.clear();
        self.asked.clear();
        let before = std::mem::take(&mut self.folders);
        let result = self.watch(vec![String::new()], &before).await;
        // Afterwards, so that a folder that stays is watched all the time.
        for folder in before.difference(&self.folders) {
            self.os.release(&self.top.join(folder));
        }
        result
    }

    /// For when something else may have changed that decides what is ignored. Costs little.
    pub async fn ask_again(&mut self) -> Result<()> {
        let known: Vec<String> = lock(&self.seen.notes).ignored.iter().cloned().collect();
        if known.is_empty() {
            return Ok(());
        }
        let still: HashSet<String> = self.ignore.ignored(&known).await?.into_iter().collect();
        let released: Vec<String> = known.into_iter().filter(|folder| !still.contains(folder)).collect();
        if released.is_empty() {
            return Ok(());
        }
        lock(&self.seen.notes).ignored = still;
        if self.reach == Reach::Folders { self.watch(released, &HashSet::new()).await } else { Ok(()) }
    }

    async fn enter(&mut self, paths: &BTreeSet<String>) -> Result<()> {
        if self.reach == Reach::Whole {
            let mut folders = existing_folders(&self.top, paths.clone()).await?;
            folders.extend(paths.iter().flat_map(|path| above(path)).map(ToOwned::to_owned));
            folders.sort_unstable();
            folders.dedup();
            folders.retain(|folder| !self.asked.contains(folder));
            return self.ask(folders).await.map(drop);
        }
        // First those that are gone or were replaced, because one of them may have moved to a new place.
        let gone: Vec<String> = self
            .folders
            .iter()
            .filter(|folder| paths.contains(*folder) || above(folder).any(|folder| paths.contains(folder)))
            .cloned()
            .collect();
        for folder in gone {
            self.os.release(&self.top.join(&folder));
            self.folders.remove(&folder);
        }
        let mut outermost: Vec<String> = Vec::new();
        for folder in existing_folders(&self.top, paths.clone()).await? {
            if !outermost.iter().any(|other| is_in(&folder, other)) {
                outermost.push(folder);
            }
        }
        self.watch(outermost, &HashSet::new()).await
    }

    /// Watches these folders and what is below them, one level at a time.
    async fn watch(&mut self, mut level: Vec<String>, held: &HashSet<String>) -> Result<()> {
        while !level.is_empty() {
            let wanted = if level.iter().any(String::is_empty) { level } else { self.ask(level).await? };
            let new: Vec<(String, bool)> = wanted
                .into_iter()
                .map(|folder| {
                    let is_new = !held.contains(&folder) && !self.folders.contains(&folder);
                    (folder, is_new)
                })
                .collect();
            let (os, top, deep) = (Arc::clone(&self.os), self.top.clone(), self.reach == Reach::Whole);
            let (done, result) = blocking(move || begin(&os, &top, new, deep)).await?;
            self.folders.extend(done);
            level = if deep { result.map(|_| Vec::new())? } else { result? };
        }
        Ok(())
    }

    /// Returns those that matter, and remembers the others.
    async fn ask(&mut self, folders: Vec<String>) -> Result<Vec<String>> {
        if folders.is_empty() {
            return Ok(folders);
        }
        let ignored: HashSet<String> = self.ignore.ignored(&folders).await?.into_iter().collect();
        if self.reach == Reach::Whole {
            self.asked.extend(folders.iter().cloned());
        }
        let wanted = folders.into_iter().filter(|folder| !ignored.contains(folder)).collect();
        lock(&self.seen.notes).ignored.extend(ignored);
        Ok(wanted)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.os.end(self.id);
        for folder in &self.folders {
            self.os.release(&self.top.join(folder));
        }
    }
}

async fn existing_folders(top: &Path, paths: BTreeSet<String>) -> Result<Vec<String>> {
    let top = top.to_owned();
    blocking(move || paths.into_iter().filter(|path| is_folder(&top.join(path))).collect()).await
}

fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|found| found.is_dir())
}

/// Returns the folders that are watched now, and the folders in them.
/// Each is read after its watch began, so that nothing falls between the two.
#[expect(clippy::disallowed_methods, reason = "runs on a thread for blocking work")]
fn begin(
    os: &Os,
    top: &Path,
    folders: Vec<(String, bool)>,
    deep: bool,
) -> (Vec<String>, Result<Vec<String>>) {
    let (mut done, mut below) = (Vec::new(), Vec::new());
    for (folder, is_new) in folders {
        let place = top.join(&folder);
        if let Err(error) = os.hold(&place, deep, is_new) {
            // Gone again, which the folder above it says, or nobody here may read it.
            let no_access = matches!(&error.kind, notify::ErrorKind::Io(error) if error.kind() == io::ErrorKind::PermissionDenied);
            if !folder.is_empty() && (no_access || !is_folder(&place)) {
                continue;
            }
            let is_missing = folder.is_empty() && !is_folder(&place);
            return (done, Err(if is_missing { missing(top) } else { cannot_watch(&error) }));
        }
        done.push(folder.clone());
        let entries = match std::fs::read_dir(&place) {
            Err(_) if !folder.is_empty() && !is_folder(&place) => continue,
            Err(error) => return (done, Err(error.into())),
            Ok(entries) => entries,
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                below.push(if folder.is_empty() { name.into_owned() } else { format!("{folder}/{name}") });
            }
        }
    }
    (done, Ok(below))
}

fn missing(top: &Path) -> Error {
    Error::not_found("folder_missing", format!("There is no folder at {}.", top.display()))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    spawn_blocking(work).await.map_err(Error::internal)
}

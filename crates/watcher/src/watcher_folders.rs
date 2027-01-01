use std::{
    collections::HashMap,
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use huxflux_kernel::{Error, Result};
use notify::{Config, ErrorKind, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};
use tokio::{sync::Notify, task::spawn_blocking};

use crate::watcher_tree::Seen;

/// One for the whole program, because an OS allows only a few. Copies are the same watcher.
#[derive(Clone)]
pub struct Watcher {
    /// Missing if the OS can't watch anything.
    os: Option<Arc<Os>>,
}

pub(crate) struct Os {
    interests: Interests,
    /// Never locked by the code that receives events, which would then wait for itself.
    folders: Mutex<Folders>,
}

struct Folders {
    watcher: RecommendedWatcher,
    needed: HashMap<PathBuf, Needed>,
    next: u64,
}

#[derive(Default)]
struct Needed {
    /// How many watches need this folder.
    times: usize,
    /// One of them needs everything below it too.
    deep: bool,
}

type Interests = Arc<Mutex<HashMap<u64, Interest>>>;

pub(crate) enum Interest {
    Files { files: Vec<PathBuf>, changed: Arc<Notify> },
    Tree(Arc<Seen>),
}

/// A watch on some files, until it is dropped.
pub struct Watch {
    os: Arc<Os>,
    id: u64,
    folders: Vec<PathBuf>,
    changed: Arc<Notify>,
}

pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for Watcher {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Watcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Watcher").field("folders", &self.folders()).finish()
    }
}

impl Watcher {
    pub fn new() -> Self {
        let interests = Interests::default();
        let told = Arc::clone(&interests);
        // Without those about reading, or reading a file would count as a change to it.
        let changes = Config::default().with_event_kinds(EventKindMask::CORE);
        let watcher = RecommendedWatcher::new(move |event| wake(&lock(&told), &event), changes);
        let os = watcher.ok().map(|watcher| {
            let folders = Folders { watcher, needed: HashMap::new(), next: 0 };
            Arc::new(Os { interests, folders: Mutex::new(folders) })
        });
        Self { os }
    }

    /// As on a system that can't watch files. Every `watch` fails.
    pub const fn unavailable() -> Self {
        Self { os: None }
    }

    /// Notices every later change, also to a file that doesn't exist yet. Read the files after this. After a change,
    /// watch again before reading, because the folder may be another one. `*` stands for everything directly in it.
    /// macOS can also report what happened just before.
    pub async fn watch(&self, files: Vec<PathBuf>) -> Result<Watch> {
        let os = self.os()?;
        let start = move || {
            let mut watch = Watch::new(os);
            files.iter().try_for_each(|file| watch.add(file))?;
            Ok(watch)
        };
        spawn_blocking(start).await.map_err(Error::internal)?
    }

    pub(crate) fn os(&self) -> Result<Arc<Os>> {
        let text = "This machine can't watch any files. Too many programs may do so.";
        self.os.clone().ok_or_else(|| Error::conflict("cannot_watch", text))
    }

    /// How many folders are watched now.
    pub fn folders(&self) -> usize {
        self.os.as_ref().map_or(0, |os| lock(&os.folders).needed.len())
    }
}

impl Os {
    pub(crate) fn begin(&self, interest: Interest) -> u64 {
        let id = {
            let mut folders = lock(&self.folders);
            folders.next += 1;
            folders.next
        };
        lock(&self.interests).insert(id, interest);
        id
    }

    pub(crate) fn end(&self, id: u64) {
        lock(&self.interests).remove(&id);
    }

    /// Call it again for a folder that may have been deleted and made again. Then it is not `new`.
    pub(crate) fn hold(&self, folder: &Path, deep: bool, new: bool) -> notify::Result<()> {
        let mut folders = lock(&self.folders);
        let deep = deep || folders.needed.get(folder).is_some_and(|needed| needed.deep);
        let mode = if deep { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
        folders.watcher.watch(folder, mode)?;
        let needed = folders.needed.entry(folder.into()).or_default();
        needed.deep = deep;
        needed.times += usize::from(new);
        Ok(())
    }

    pub(crate) fn release(&self, folder: &Path) {
        let mut folders = lock(&self.folders);
        let Some(needed) = folders.needed.get_mut(folder) else { return };
        needed.times -= 1;
        if needed.times == 0 {
            folders.needed.remove(folder);
            // Fails if the folder is gone, which ended the watch.
            folders.watcher.unwatch(folder).ok();
        }
    }
}

impl Watch {
    fn new(os: Arc<Os>) -> Self {
        let changed = Arc::new(Notify::new());
        let id = os.begin(Interest::Files { files: Vec::new(), changed: Arc::clone(&changed) });
        Self { os, id, folders: Vec::new(), changed }
    }

    fn add(&mut self, file: &Path) -> Result<()> {
        loop {
            let (folder, real_file) = nearest_folder(file)?;
            if let Some(Interest::Files { files, .. }) = lock(&self.os.interests).get_mut(&self.id) {
                files.push(real_file);
            }
            let is_new = !self.folders.contains(&folder);
            // Also if it is known, because it may have been deleted and made again.
            let started = self.os.hold(&folder, false, is_new);
            if started.is_ok() && is_new {
                self.folders.push(folder.clone());
            }
            // A folder further down may have appeared, or this one may be gone, just before the watch began.
            if nearest_folder(file)?.0 == folder {
                return started.map_err(|error| cannot_watch(&error));
            }
        }
    }

    /// Returns at once if something changed since this watch began. Changes that come together count as one.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.os.end(self.id);
        for folder in &self.folders {
            self.os.release(folder);
        }
    }
}

/// The closest folder above the file that exists, and the file's path without symbolic links.
fn nearest_folder(file: &Path) -> Result<(PathBuf, PathBuf)> {
    for folder in file.ancestors().skip(1) {
        if let Ok(real) = folder.canonicalize()
            && let Ok(rest) = file.strip_prefix(folder)
            && real.is_dir()
        {
            let real_file = real.join(rest);
            return Ok((real, real_file));
        }
    }
    Err(Error::invalid("invalid_path", format!("{} is not a full path.", file.display())))
}

fn wake(interests: &HashMap<u64, Interest>, event: &notify::Result<Event>) {
    // Without a path, or if the OS dropped events, anything may have changed.
    let paths = event.as_ref().ok().filter(|event| !event.need_rescan() && !event.paths.is_empty());
    for interest in interests.values() {
        match interest {
            Interest::Files { files, changed } => {
                let is_about = |path: &PathBuf| files.iter().any(|file| concerns(path, file));
                if paths.is_none_or(|event| event.paths.iter().any(is_about)) {
                    changed.notify_one();
                }
            }
            Interest::Tree(seen) => seen.note(paths.map(|event| event.paths.as_slice())),
        }
    }
}

fn concerns(path: &Path, file: &Path) -> bool {
    file.starts_with(path) || (file.ends_with("*") && path.parent() == file.parent())
}

pub(crate) fn cannot_watch(error: &notify::Error) -> Error {
    let text = match error.kind {
        ErrorKind::MaxFilesWatch => {
            "This machine can't watch more folders. Raise fs.inotify.max_user_watches.".to_owned()
        }
        _ => format!("This machine can't watch a folder. {error}"),
    };
    Error::conflict("cannot_watch", text)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::time::Duration;

    use tokio::{fs, time::timeout};

    use notify::{EventKind, event::Flag};

    use super::*;

    #[expect(clippy::disallowed_methods, reason = "it may not wait asynchronously while it holds the lock")]
    #[tokio::test]
    async fn a_folder_that_appears_just_before_the_watch_begins_is_noticed() {
        let top = tempfile::tempdir().unwrap();
        let folder = top.path().join("folder");
        let os = Watcher::new().os.unwrap();
        let mut watch = Watch::new(Arc::clone(&os));
        let file = folder.join("file");
        let adding = {
            let stuck = lock(&os.folders);
            let adding = spawn_blocking(move || watch.add(&file).map(|()| watch));
            // Long enough to look for the folder, and then to wait for the lock.
            std::thread::sleep(Duration::from_millis(200));
            std::fs::DirBuilder::new().create(&folder).unwrap();
            drop(stuck);
            adding
        };
        let watch = adding.await.unwrap().unwrap();
        fs::write(folder.join("file"), "1").await.unwrap();
        timeout(Duration::from_secs(10), watch.changed()).await.unwrap();
    }

    /// macOS says where it dropped events, which can be anywhere above or below.
    #[tokio::test]
    async fn dropped_events_with_a_place_count_everywhere() {
        let changed = Arc::new(Notify::new());
        let interest = Interest::Files { files: vec!["/a/file".into()], changed: Arc::clone(&changed) };
        let event = Event::new(EventKind::Other).add_path("/b".into()).set_flag(Flag::Rescan);
        wake(&HashMap::from([(1, interest)]), &Ok(event));
        timeout(Duration::from_secs(1), changed.notified()).await.unwrap();
    }

    /// Fills the kernel's real queue, so the change that matters is among the events it drops.
    #[tokio::test]
    async fn events_that_the_os_drops_count_as_a_change() {
        let most: usize = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
            .await
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let top = tempfile::tempdir().unwrap();
        let (noisy, quiet) = (top.path().join("noisy"), top.path().join("quiet"));
        fs::create_dir(&noisy).await.unwrap();
        fs::create_dir(&quiet).await.unwrap();
        let watcher = Watcher::new();
        let _noise = watcher.watch(vec![noisy.join("file")]).await.unwrap();
        let watch = watcher.watch(vec![quiet.join("file")]).await.unwrap();

        let interests = Arc::clone(&watcher.os.as_ref().unwrap().interests);
        spawn_blocking(move || {
            // Nothing is read from the queue while this is locked.
            let stuck = lock(&interests);
            for number in 0..=most {
                let file = noisy.join(number.to_string());
                std::os::unix::fs::symlink("x", file).unwrap();
            }
            std::os::unix::fs::symlink("x", quiet.join("file")).unwrap();
            drop(stuck);
        })
        .await
        .unwrap();
        timeout(Duration::from_secs(20), watch.changed()).await.unwrap();
    }
}

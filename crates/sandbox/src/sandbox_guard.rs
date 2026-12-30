//! Ends a program when someone outside replaces something that is closed to it. On Linux, the new file would be open,
//! and many programs save a file by putting a new one in its place.

use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

use huxflux_kernel::{Error, Result};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use rustix::process::{Pid, Signal, kill_process};
use tokio::{fs, sync::Notify, task::AbortHandle};

/// What is at a path. The time tells a new file apart that got the number of an old one.
type Identity = Option<(u64, u64, Option<SystemTime>)>;

/// Works while it is kept.
pub(crate) struct Guard {
    task: AbortHandle,
    _watcher: RecommendedWatcher,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Guard {
    /// `mark` is something in the arguments of only this program.
    pub(crate) async fn over(
        paths: Vec<PathBuf>,
        mark: PathBuf,
        replaced: Arc<Mutex<Option<PathBuf>>>,
    ) -> Result<Self> {
        let mut known = Vec::new();
        for path in paths {
            known.push((identity(&path).await, path));
        }
        let changed = Arc::new(Notify::new());
        let mut watcher = notify::recommended_watcher({
            let paths: Vec<_> = known.iter().map(|(_, path)| path.clone()).collect();
            let changed = Arc::clone(&changed);
            move |event: notify::Result<Event>| {
                let is_other = event.is_ok_and(|event| {
                    !event.need_rescan() && !event.paths.iter().any(|path| paths.contains(path))
                });
                if !is_other {
                    changed.notify_one();
                }
            }
        })
        .map_err(Error::internal)?;
        let mut folders: Vec<_> = known.iter().filter_map(|(_, path)| path.parent()).collect();
        folders.sort_unstable();
        folders.dedup();
        for folder in folders {
            watcher.watch(folder, RecursiveMode::NonRecursive).map_err(Error::internal)?;
        }
        // Something could have changed before it was watched.
        changed.notify_one();
        let task = tokio::spawn({
            async move {
                loop {
                    changed.notified().await;
                    for (before, path) in &mut known {
                        let now = identity(path).await;
                        if now != *before {
                            // Without a program yet, it will start with what is there now.
                            let programs = running(&mark).await;
                            if !programs.is_empty() {
                                *replaced.lock().unwrap_or_else(PoisonError::into_inner) = Some(path.clone());
                            }
                            for id in programs {
                                // It gets no time to finish, because it could use that. Fails if it has ended.
                                kill_process(id, Signal::KILL).ok();
                            }
                        }
                        *before = now;
                    }
                }
            }
        });
        Ok(Self { task: task.abort_handle(), _watcher: watcher })
    }
}

async fn identity(path: &Path) -> Identity {
    let data = fs::symlink_metadata(path).await.ok()?;
    Some((data.dev(), data.ino(), data.created().ok()))
}

/// Both the outer and the inner process of the one program.
async fn running(mark: &Path) -> Vec<Pid> {
    let mut found = Vec::new();
    let Ok(mut processes) = fs::read_dir("/proc").await else { return found };
    let mark = mark.as_os_str().as_encoded_bytes();
    while let Ok(Some(process)) = processes.next_entry().await {
        let id = process.file_name().to_string_lossy().parse().ok().and_then(Pid::from_raw);
        let Some(id) = id else { continue };
        let arguments = fs::read(process.path().join("cmdline")).await.unwrap_or_default();
        if arguments.windows(mark.len()).any(|part| part == mark) {
            found.push(id);
        }
    }
    found
}

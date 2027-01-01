//! Every rule holds for both ways of watching, so the one that macOS and Windows use is tested too.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use huxflux_kernel::Result;
use huxflux_watcher::{Changed, Ignore, Reach, Tree, Watcher};
use tempfile::TempDir;
use tokio::{fs, time::timeout};

use crate::support::place;

const BOTH: [Reach; 2] = [Reach::Folders, Reach::Whole];

/// Ignores folders by name, and what is in them.
pub(crate) struct Names(pub(crate) Mutex<Vec<&'static str>>);

/// macOS tells later, but in order: once it told about this file, it told everything from before.
pub(crate) async fn hear_all(tree: &mut Tree, top: &Path) {
    while cfg!(target_os = "macos") {
        fs::write(top.join("settled"), "x").await.unwrap();
        tree.changed().await;
        if matches!(tree.take().await.unwrap(), Changed::Paths(paths) if paths.contains("settled")) {
            break;
        }
    }
}

#[async_trait]
impl Ignore for Names {
    async fn ignored(&self, folders: &[String]) -> Result<Vec<String>> {
        let names = self.0.lock().unwrap();
        let is_ignored = |folder: &&String| folder.split('/').any(|part| names.contains(&part));
        Ok(folders.iter().filter(is_ignored).cloned().collect())
    }
}

struct Work {
    top: PathBuf,
    watcher: Watcher,
    rules: Arc<Names>,
    tree: Tree,
    _files: TempDir,
}

async fn work(reach: Reach, folders: &[&str]) -> Work {
    let (files, top) = place();
    for folder in folders {
        fs::create_dir_all(top.join(folder)).await.unwrap();
    }
    let rules = Arc::new(Names(Mutex::new(vec!["out"])));
    let watcher = Watcher::new();
    let tree = watcher.tree(&top, reach, Arc::<Names>::clone(&rules)).await.unwrap();
    let mut work = Work { top, watcher, rules, tree, _files: files };
    work.settle().await;
    work
}

impl Work {
    async fn write(&self, path: &str) {
        fs::write(self.top.join(path), "x").await.unwrap();
    }

    /// Takes until a changed path covers this one. Returns all that came with it.
    async fn until(&mut self, path: &str) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        let waiting = async {
            loop {
                self.tree.changed().await;
                let Changed::Paths(paths) = self.tree.take().await.unwrap() else { panic!("too much") };
                all.extend(paths);
                if all.iter().any(|changed| Path::new(path).starts_with(changed)) {
                    return;
                }
            }
        };
        assert!(timeout(Duration::from_secs(10), waiting).await.is_ok(), "no {path}");
        all
    }

    /// Forgets what happened so far. One write can be several changes, and `until` returns at the first.
    /// The OS's changes are handled before a new watch begins, so none of them can come later.
    async fn settle(&mut self) {
        self.watcher.watch(vec![self.top.join("nothing")]).await.unwrap();
        self.tree.take().await.unwrap();
        hear_all(&mut self.tree, &self.top).await;
        // The news about one file can come in several parts.
        while cfg!(target_os = "macos") && !self.is_quiet().await {}
    }

    async fn is_quiet(&mut self) -> bool {
        while timeout(Duration::from_millis(200), self.tree.changed()).await.is_ok() {
            if self.tree.take().await.unwrap() != Changed::Paths(BTreeSet::new()) {
                return false;
            }
        }
        true
    }
}

#[tokio::test]
async fn a_change_at_any_depth_is_named() {
    for reach in BOTH {
        let mut work = work(reach, &["a/b/c"]).await;
        assert!(work.is_quiet().await);
        for path in ["one", "a/two", "a/b/c/å \"three\"\n"] {
            work.write(path).await;
            assert!(work.until(path).await.contains(path), "{reach:?}");
        }
        fs::remove_file(work.top.join("a/two")).await.unwrap();
        work.until("a/two").await;
    }
}

#[tokio::test]
async fn files_in_new_folders_are_noticed_from_the_first_moment() {
    for reach in BOTH {
        let mut work = work(reach, &[]).await;
        for round in 0..20 {
            let folder = format!("{round}/x/y");
            fs::create_dir_all(work.top.join(&folder)).await.unwrap();
            // The time between the two differs each round.
            tokio::time::sleep(Duration::from_micros(round * 150)).await;
            let file = format!("{folder}/file");
            work.write(&file).await;
            work.until(&file).await;
            // By now it is watched itself, however it was found.
            while timeout(Duration::from_millis(20), work.tree.changed()).await.is_ok() {
                work.tree.take().await.unwrap();
            }
            work.write(&file).await;
            work.until(&file).await;
        }
    }
}

#[tokio::test]
async fn ignored_folders_say_nothing_and_have_no_watch() {
    for reach in BOTH {
        let mut work = work(reach, &["out/deep", "src"]).await;
        let watched = work.watcher.folders();
        assert_eq!(watched, if reach == Reach::Folders { 2 } else { 1 });
        work.write("out/deep/file").await;
        assert!(work.is_quiet().await, "{reach:?}");
        fs::create_dir_all(work.top.join("src/out/more")).await.unwrap();
        work.write("src/out/more/file").await;
        assert!(work.is_quiet().await, "{reach:?}: made later");
        assert_eq!(work.watcher.folders(), watched);
    }
}

#[tokio::test]
async fn a_folder_that_moves_is_followed() {
    for reach in BOTH {
        let mut work = work(reach, &["old/deep", "other"]).await;
        fs::rename(work.top.join("old"), work.top.join("new")).await.unwrap();
        let paths = work.until("new/deep").await;
        assert!(paths.contains("old") && paths.contains("new"), "{paths:?}");
        // With one watch for all, Linux uses the old names until it has handled the move.
        work.settle().await;
        work.write("new/deep/file").await;
        let paths = work.until("new/deep/file").await;
        assert!(!paths.contains("old/deep/file"), "{reach:?}: {paths:?}");
        // Another one takes its place.
        fs::create_dir(work.top.join("old")).await.unwrap();
        work.until("old").await;
        work.settle().await;
        work.write("old/file").await;
        work.until("old/file").await;
    }
}

#[tokio::test]
async fn a_folder_that_is_made_again_is_watched_again() {
    for reach in BOTH {
        let mut work = work(reach, &["a/b"]).await;
        fs::remove_dir_all(work.top.join("a")).await.unwrap();
        fs::create_dir_all(work.top.join("a/b")).await.unwrap();
        work.until("a/b").await;
        while timeout(Duration::from_millis(100), work.tree.changed()).await.is_ok() {
            work.tree.take().await.unwrap();
        }
        work.write("a/b/file").await;
        work.until("a/b/file").await;
    }
}

#[tokio::test]
async fn new_rules_apply_when_asked_again() {
    for reach in BOTH {
        let mut work = work(reach, &["out", "src/deep"]).await;
        work.rules.0.lock().unwrap().clear();
        work.tree.ask_again().await.unwrap();
        work.write("out/file").await;
        work.until("out/file").await;
        work.settle().await;

        *work.rules.0.lock().unwrap() = vec!["src"];
        work.tree.start_over().await.unwrap();
        work.write("src/deep/file").await;
        // Events come in order, so nothing about the earlier file can follow this one.
        work.write("later").await;
        let seen = work.until("later").await;
        assert!(!seen.iter().any(|path| path.starts_with("src")), "{reach:?}: {seen:?}");
        work.write("out/other").await;
        work.until("out/other").await;
        assert_eq!(work.watcher.folders(), if reach == Reach::Folders { 2 } else { 1 });
    }
}

#[tokio::test]
async fn very_many_changes_count_as_everything() {
    for reach in BOTH {
        let mut work = work(reach, &["a"]).await;
        for number in 0..=1000 {
            work.write(&number.to_string()).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        work.tree.changed().await;
        assert_eq!(work.tree.take().await.unwrap(), Changed::Everything);
        work.write("a/file").await;
        work.until("a/file").await;
    }
}

#[tokio::test]
async fn trees_and_files_share_folders_and_release_them() {
    for reach in BOTH {
        let mut work = work(reach, &["a"]).await;
        let again = work.watcher.tree(&work.top, reach, Arc::<Names>::clone(&work.rules)).await.unwrap();
        let file = work.watcher.watch(vec![work.top.join("file")]).await.unwrap();
        drop(again);
        drop(file);
        work.write("a/file").await;
        work.until("a/file").await;
        work.write("file").await;
        work.until("file").await;
        work.tree.start_over().await.unwrap();
        let Work { watcher, tree, .. } = work;
        drop(tree);
        assert_eq!(watcher.folders(), 0, "{reach:?}");
    }
}

#[tokio::test]
async fn a_folder_that_is_missing_is_an_error() {
    let (_files, top) = place();
    let rules: Arc<Names> = Arc::new(Names(Mutex::default()));
    for reach in BOTH {
        let missing = Watcher::new().tree(&top.join("missing"), reach, Arc::<Names>::clone(&rules)).await;
        assert_eq!(missing.err().unwrap().code(), "folder_missing");
        let refused = Watcher::unavailable().tree(&top, reach, Arc::<Names>::clone(&rules)).await;
        assert_eq!(refused.err().unwrap().code(), "cannot_watch");
    }
}

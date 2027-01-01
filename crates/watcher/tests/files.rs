use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_watcher::{Reach, Watch, Watcher};
use tokio::{fs, time::timeout};

use crate::{
    support::place,
    tree::{Names, hear_all},
};

async fn is_woken(watch: &Watch) -> bool {
    timeout(Duration::from_secs(10), watch.changed()).await.is_ok()
}

async fn stays_quiet(watch: &Watch) -> bool {
    timeout(Duration::from_millis(200), watch.changed()).await.is_err()
}

async fn on(watcher: &Watcher, file: &Path) -> Watch {
    watcher.watch(vec![file.into()]).await.unwrap()
}

/// Until macOS has told everything about before.
async fn settle(watcher: &Watcher, top: &Path, watch: &Watch) {
    let mut tree = watcher.tree(top, Reach::Whole, Arc::new(Names(Mutex::default()))).await.unwrap();
    hear_all(&mut tree, top).await;
    drop(tree);
    while cfg!(target_os = "macos") && !stays_quiet(watch).await {}
}

#[tokio::test]
async fn a_file_that_is_written_replaced_or_deleted_has_changed() {
    let (_top, top) = place();
    let (file, new) = (top.join("file"), top.join("new"));
    let watcher = Watcher::new();
    let watch = on(&watcher, &file).await;
    settle(&watcher, &top, &watch).await;
    assert!(stays_quiet(&watch).await);
    fs::write(&file, "1").await.unwrap();
    assert!(is_woken(&watch).await, "made");
    for step in ["replaced", "replaced again"] {
        fs::write(&new, step).await.unwrap();
        let watch = on(&watcher, &file).await;
        fs::rename(&new, &file).await.unwrap();
        assert!(is_woken(&watch).await, "{step}");
    }
    let watch = on(&watcher, &file).await;
    fs::remove_file(&file).await.unwrap();
    assert!(is_woken(&watch).await, "deleted");
}

#[tokio::test]
async fn a_change_before_anyone_waits_is_not_lost() {
    let (_top, top) = place();
    let watcher = Watcher::new();
    let watch = on(&watcher, &top.join("file")).await;
    for number in 0..100 {
        fs::write(top.join("file"), number.to_string()).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(is_woken(&watch).await);
    assert!(stays_quiet(&watch).await, "many changes together count as one");
}

#[tokio::test]
async fn other_files_and_reading_do_not_count() {
    let (_top, top) = place();
    fs::write(top.join("file"), "1").await.unwrap();
    let watcher = Watcher::new();
    let watch = on(&watcher, &top.join("file")).await;
    settle(&watcher, &top, &watch).await;
    fs::write(top.join("file.lock"), "1").await.unwrap();
    fs::remove_file(top.join("file.lock")).await.unwrap();
    fs::read(top.join("file")).await.unwrap();
    assert!(stays_quiet(&watch).await);
}

#[tokio::test]
async fn a_star_stands_for_everything_directly_in_a_folder() {
    let (_top, folder) = place();
    let watcher = Watcher::new();
    let watch = on(&watcher, &folder.join("*")).await;
    fs::create_dir(folder.join("new")).await.unwrap();
    assert!(is_woken(&watch).await);
    settle(&watcher, &folder, &watch).await;
    fs::write(folder.join("new/deeper"), "1").await.unwrap();
    assert!(stays_quiet(&watch).await);
}

#[tokio::test]
async fn a_folder_can_appear_and_come_back_later() {
    let (_top, top) = place();
    let file = top.join("a/b/file");
    let watcher = Watcher::new();
    for round in ["first", "second"] {
        let watch = on(&watcher, &file).await;
        fs::create_dir(top.join("a")).await.unwrap();
        assert!(is_woken(&watch).await, "{round}: a folder above it");
        let watch = on(&watcher, &file).await;
        fs::create_dir(top.join("a/b")).await.unwrap();
        assert!(is_woken(&watch).await, "{round}: its folder");
        let watch = on(&watcher, &file).await;
        fs::write(&file, round).await.unwrap();
        assert!(is_woken(&watch).await, "{round}: the file");
        let watch = on(&watcher, &file).await;
        fs::remove_dir_all(top.join("a")).await.unwrap();
        assert!(is_woken(&watch).await, "{round}: all of it deleted");
    }
}

#[tokio::test]
async fn a_folder_that_was_replaced_is_watched_again() {
    let (_top, top) = place();
    let file = top.join("a/file");
    fs::create_dir(top.join("a")).await.unwrap();
    let watcher = Watcher::new();
    let old = on(&watcher, &file).await;
    fs::rename(top.join("a"), top.join("old")).await.unwrap();
    fs::create_dir(top.join("a")).await.unwrap();
    assert!(is_woken(&old).await);
    let watch = on(&watcher, &file).await;
    drop(old);
    fs::write(&file, "1").await.unwrap();
    assert!(is_woken(&watch).await);
}

#[tokio::test]
async fn folders_are_released_with_the_last_watch() {
    let (_top, top) = place();
    let watcher = Watcher::new();
    let both = watcher.watch(vec![top.join("one"), top.join("two")]).await.unwrap();
    let one = on(&watcher, &top.join("one")).await;
    assert_eq!(watcher.folders(), 1);
    drop(both);
    assert_eq!(watcher.folders(), 1);
    fs::write(top.join("one"), "1").await.unwrap();
    assert!(is_woken(&one).await);
    drop(one);
    assert_eq!(watcher.folders(), 0);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_os_stops_watching_a_released_folder() {
    use std::os::unix::fs::MetadataExt;

    let (_top, top) = place();
    let folder = format!("ino:{:x} ", fs::metadata(&top).await.unwrap().ino());
    let is_watched = async || {
        let mut open = fs::read_dir("/proc/self/fdinfo").await.unwrap();
        while let Some(entry) = open.next_entry().await.unwrap() {
            // Other tests close files in the meantime.
            if fs::read_to_string(entry.path()).await.is_ok_and(|text| text.contains(&folder)) {
                return true;
            }
        }
        false
    };
    let watcher = Watcher::new();
    let watch = on(&watcher, &top.join("file")).await;
    assert!(is_watched().await);
    drop(watch);
    assert!(!is_watched().await);
}

#[cfg(unix)]
#[tokio::test]
async fn a_path_can_lead_through_a_link() {
    let (_top, top) = place();
    fs::create_dir(top.join("real")).await.unwrap();
    fs::symlink(top.join("real"), top.join("link")).await.unwrap();
    let watcher = Watcher::new();
    let watch = on(&watcher, &top.join("link/file")).await;
    fs::write(top.join("real/file"), "1").await.unwrap();
    assert!(is_woken(&watch).await);
}

#[tokio::test]
async fn a_system_that_cannot_watch_says_so() {
    let refused = Watcher::unavailable().watch(vec!["/file".into()]).await;
    assert_eq!(refused.err().unwrap().code(), "cannot_watch");
}

//! What would be lost with a copy of a repository, and the file that keeps it.

use std::path::PathBuf;

use huxflux_git::Git;
use huxflux_testkit::version_control::{Place, write};
use huxflux_vcs::{Revision, Unsaved, VersionControl, Workspace};
use tokio::fs;

use crate::support::{commit_all, downloaded, from, git, head, place};

async fn work() -> (Place<Git>, PathBuf, Workspace) {
    let place = place().await;
    let copy = downloaded(&place).await;
    let workspace = place.workspace("a");
    Git.create_workspace(&workspace, &from(&copy, "a", None)).await.unwrap();
    (place, copy, workspace)
}

async fn unsaved(workspace: &Workspace) -> Unsaved {
    Git.unsaved(workspace).await.unwrap()
}

/// What anyone gets who fetches from the packed file, with a way to read files in it.
async fn unpacked(place: &Place<Git>, workspace: &Workspace, found: &Unsaved) -> Vec<String> {
    let file = place.repository.with_file_name("work.bundle");
    assert_eq!(Git.pack(workspace, found, &file).await.unwrap(), "bundle");
    let from = file.to_string_lossy();
    git(&place.repository, &["fetch", "--quiet", &from, "refs/heads/*:refs/heads/*"]).await;
    found.pieces.iter().map(|piece| format!("huxflux/saved/{}", piece.0.split_at(16).0)).collect()
}

#[tokio::test]
async fn unfinished_work_fits_in_a_file() {
    let (place, _, workspace) = work().await;
    let folder = &workspace.folder;
    assert_eq!(unsaved(&workspace).await, Unsaved::default());

    write(folder, "done.txt", "1").await;
    let commit = commit_all(folder).await;
    assert_eq!(unsaved(&workspace).await.pieces, [Revision(commit.clone())], "committed is not saved");
    write(folder, "edit.txt", "changed").await;
    write(folder, "config/.env", "KEY=1").await;
    git(folder, &["add", "edit.txt"]).await;
    let before = (head(&workspace).await, git(folder, &["status", "--porcelain"]).await);
    let found = unsaved(&workspace).await;
    assert_eq!(found, unsaved(&workspace).await, "the same work has the same name");

    let lines = unpacked(&place, &workspace, &found).await;
    assert_eq!(lines.len(), 1);
    let there = async |name: &str| git(&place.repository, &["show", &format!("{}:{name}", lines[0])]).await;
    assert_eq!((there("done.txt").await, there("edit.txt").await), ("1".into(), "changed".into()));
    assert_eq!(there("config/.env").await, "KEY=1", "nobody else sees the file");
    assert_eq!(git(&place.repository, &["rev-parse", &format!("{}~", lines[0])]).await, commit);
    assert_eq!((head(&workspace).await, git(folder, &["status", "--porcelain"]).await), before);
    let names = git(folder, &["for-each-ref"]).await;
    assert!(!names.contains("huxflux"), "the repository gets no new names: {names}");
}

#[tokio::test]
async fn nothing_is_forgotten() {
    let (place, copy, workspace) = work().await;
    let folder = &workspace.folder;
    git(folder, &["switch", "--quiet", "--create", "left-behind"]).await;
    write(folder, "left.txt", "1").await;
    let left = commit_all(folder).await;
    git(folder, &["switch", "--quiet", "a"]).await;
    write(folder, "edit.txt", "aside").await;
    git(folder, &["-c", "user.name=T", "-c", "user.email=t@example.com", "stash", "--quiet"]).await;
    let aside = git(&copy, &["rev-parse", "refs/stash"]).await;
    let other = place.workspace("other").folder;
    git(folder, &["worktree", "add", "--quiet", "-b", "side", &other.to_string_lossy()]).await;
    write(&other, "side.txt", "3").await;
    fs::create_dir_all(folder.join("nested")).await.unwrap();
    git(&folder.join("nested"), &["init", "--quiet"]).await;
    write(folder, "nested/a.txt", "4").await;

    let found = unsaved(&workspace).await;
    assert_eq!(found.left_out, ["nested/"]);
    assert_eq!(found.pieces.len(), 3, "{found:?}");
    for wanted in [left, aside] {
        assert!(found.pieces.contains(&Revision(wanted)), "{found:?}");
    }
    let lines = unpacked(&place, &workspace, &found).await;
    let mut files = String::new();
    for line in &lines {
        files += &git(&place.repository, &["ls-tree", "--name-only", line]).await;
        files += "\n";
    }
    assert!(files.contains("side.txt") && files.contains("left.txt"), "{files}");
}

//! What would be lost with a copy of a repository, and where it goes instead.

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

#[tokio::test]
async fn unfinished_work_goes_to_a_branch_of_its_own() {
    let (place, _, workspace) = work().await;
    let folder = &workspace.folder;
    assert_eq!(unsaved(&workspace).await, Unsaved::default());

    write(folder, "done.txt", "1").await;
    let commit = commit_all(folder).await;
    assert_eq!(unsaved(&workspace).await.pieces, [Revision(commit.clone())], "committed is not saved");
    write(folder, "edit.txt", "changed").await;
    write(folder, "new.txt", "2").await;
    git(folder, &["add", "edit.txt"]).await;
    let before = (head(&workspace).await, git(folder, &["status", "--porcelain"]).await);
    let found = unsaved(&workspace).await;
    assert_eq!(found, unsaved(&workspace).await, "the same work has the same name");

    let tried = Git.rescue(&workspace, &found, true).await.unwrap();
    let branches = async || git(&place.repository, &["branch", "--format=%(refname:short)"]).await;
    assert_eq!(branches().await, "main");
    let sent = Git.rescue(&workspace, &found, false).await.unwrap();
    assert_eq!((&sent, sent.lines.len()), (&tried, 1));
    assert_eq!(Git.rescue(&workspace, &found, false).await.unwrap(), sent, "it can be repeated");
    let there =
        async |name: &str| git(&place.repository, &["show", &format!("{}:{name}", sent.lines[0])]).await;
    assert_eq!((there("done.txt").await, there("new.txt").await), ("1".into(), "2".into()));
    assert_eq!(there("edit.txt").await, "changed");
    assert_eq!(git(&place.repository, &["rev-parse", &format!("{}~", sent.lines[0])]).await, commit);
    assert_eq!((head(&workspace).await, git(folder, &["status", "--porcelain"]).await), before);
    assert_eq!(unsaved(&workspace).await, Unsaved::default(), "now it is somewhere else");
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
    let sent = Git.rescue(&workspace, &found, false).await.unwrap();
    assert_eq!(git(&place.repository, &["show", &format!("{}:side.txt", sent.lines[0])]).await, "3");
}

#[tokio::test]
async fn without_a_way_to_push_it_fits_in_a_file() {
    let (place, _, workspace) = work().await;
    let folder = &workspace.folder;
    write(folder, "new.txt", "2").await;
    write(folder, "config/.env", "KEY=1").await;
    let found = unsaved(&workspace).await;
    assert_eq!(found.secret.as_deref(), Some("config/.env"), "others may see the repository");
    git(folder, &["remote", "set-url", "origin", "/nowhere"]).await;
    for only_try in [true, false] {
        let failed = Git.rescue(&workspace, &found, only_try).await.unwrap_err();
        assert_eq!(failed.code(), "push_failed");
    }
    let file = place.repository.with_file_name("work.bundle");
    assert_eq!(Git.pack(&workspace, &found, &file).await.unwrap(), "bundle");
    let from = file.to_string_lossy();
    git(&place.repository, &["fetch", "--quiet", &from, "refs/heads/*:refs/heads/*"]).await;
    let line = format!("huxflux/saved/{}", found.pieces[0].0.split_at(16).0);
    assert_eq!(git(&place.repository, &["show", &format!("{line}:config/.env")]).await, "KEY=1");
    let names = git(&workspace.folder, &["for-each-ref"]).await;
    assert!(!names.contains("huxflux"), "the repository gets no new names: {names}");
}

#[tokio::test]
async fn a_rejected_line_is_never_replaced() {
    let (place, _, workspace) = work().await;
    write(&workspace.folder, "new.txt", "2").await;
    let found = unsaved(&workspace).await;
    let line = format!("huxflux/saved/{}", found.pieces[0].0.split_at(16).0);
    git(&place.repository, &["switch", "--quiet", "--create", &line]).await;
    write(&place.repository, "theirs.txt", "1").await;
    let theirs = commit_all(&place.repository).await;
    assert!(Git.rescue(&workspace, &found, false).await.is_err());
    assert_eq!(git(&place.repository, &["rev-parse", &line]).await, theirs);
}

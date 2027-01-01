//! What would be lost with a copy of a repository, and the file that keeps it.

use std::path::PathBuf;

use huxflux_git::Git;
use huxflux_testkit::version_control::{Place, write};
use huxflux_vcs::{NewWorkspace, Revision, Unsaved, VersionControl, Workspace};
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
    let clean = unsaved(&workspace).await;
    assert!(clean.pieces.is_empty() && clean.left_out.is_empty(), "{clean:?}");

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

/// Everything of the workspace in one file, and what it has to become again.
async fn packed(place: &Place<Git>, workspace: &Workspace) -> (Unsaved, Vec<PathBuf>) {
    let (found, file) = (unsaved(workspace).await, place.repository.with_file_name("work.bundle"));
    Git.pack(workspace, &found, &file).await.unwrap();
    (found, vec![file])
}

/// A second download, as on another machine, and a workspace that is to be made there.
async fn elsewhere(place: &Place<Git>) -> (Workspace, NewWorkspace) {
    let copy = place.repository.with_file_name("elsewhere");
    let from_there = place.repository.to_string_lossy().into_owned();
    Git.download(&from_there, &copy).await.unwrap();
    (place.workspace("there"), from(&copy, "a", None))
}

#[tokio::test]
async fn work_goes_on_from_another_copy_of_the_repository() {
    let (place, _, workspace) = work().await;
    let folder = &workspace.folder;
    write(folder, "done.txt", "1").await;
    let commit = commit_all(folder).await;
    write(folder, "edit.txt", "changed").await;
    fs::remove_file(folder.join("done.txt")).await.unwrap();
    write(folder, "config/.env", "KEY=1").await;
    let (found, files) = packed(&place, &workspace).await;
    let was = found.now.unwrap();
    assert_eq!(was.revision, commit);

    let (there, new) = elsewhere(&place).await;
    for _ in 0..2 {
        // The second time as after an interruption.
        Git.bring_back(&there, &new, &was, &files).await.unwrap();
        assert_eq!(head(&there).await, commit);
        assert_eq!(Git.current_line(&there).await.unwrap().name.as_deref(), Some("a"));
        let status = async |workspace: &Workspace| git(&workspace.folder, &["status", "--porcelain"]).await;
        assert_eq!(status(&there).await, status(&workspace).await, "the same is unfinished");
        assert_eq!(fs::read_to_string(there.folder.join("config/.env")).await.unwrap(), "KEY=1");
    }
    assert_eq!(unsaved(&there).await.now.unwrap(), was);
    assert_eq!(git(&new.repository, &["branch", "--format=%(refname:short)"]).await.lines().count(), 2);
    let (now, before) = (Git.state(&there).await.unwrap(), Git.state(&workspace).await.unwrap());
    assert_eq!(now.base, before.base, "it is compared with the same");

    // An older disk came back, such as from an earlier snapshot.
    write(&there.folder, "edit.txt", "older").await;
    Git.bring_back(&there, &new, &was, &files).await.unwrap();
    assert_eq!(fs::read_to_string(there.folder.join("edit.txt")).await.unwrap(), "changed");
    assert_eq!(Git.current_line(&there).await.unwrap().name.as_deref(), Some("a"));
}

#[tokio::test]
async fn work_of_others_under_the_same_name_stays() {
    let (place, _, workspace) = work().await;
    write(&workspace.folder, "mine.txt", "1").await;
    commit_all(&workspace.folder).await;
    let (found, files) = packed(&place, &workspace).await;
    let was = found.now.unwrap();
    git(&place.repository, &["branch", "a"]).await;
    let (there, new) = elsewhere(&place).await;
    Git.bring_back(&there, &new, &was, &files).await.unwrap();
    assert_eq!(Git.current_line(&there).await.unwrap().name.as_deref(), Some("a"), "it only goes on");
    Git.remove_workspace(&there, true).await.unwrap();
    git(&new.repository, &["branch", "-D", "a"]).await;

    let other = place.workspace("other").folder;
    git(&place.repository, &["worktree", "add", "--quiet", &other.to_string_lossy(), "a"]).await;
    write(&other, "theirs.txt", "2").await;
    let theirs = commit_all(&other).await;
    Git.fetch(&new.repository, None).await.unwrap();
    Git.bring_back(&there, &new, &was, &files).await.unwrap();
    assert_eq!(Git.current_line(&there).await.unwrap().name.as_deref(), Some("a-2"));
    assert_eq!(git(&new.repository, &["rev-parse", "origin/a"]).await, theirs);

    // A branch that is here belongs to the user, also if it is only older.
    Git.remove_workspace(&there, true).await.unwrap();
    git(&place.repository, &["worktree", "remove", "--force", &other.to_string_lossy()]).await;
    git(&place.repository, &["branch", "-D", "a"]).await;
    Git.fetch(&new.repository, None).await.unwrap();
    git(&new.repository, &["branch", "-D", "a-2"]).await;
    let old = git(&new.repository, &["rev-parse", "origin/HEAD"]).await;
    git(&new.repository, &["branch", "a", &old]).await;
    Git.bring_back(&there, &new, &was, &files).await.unwrap();
    assert_eq!(Git.current_line(&there).await.unwrap().name.as_deref(), Some("a-2"));
    assert_eq!(git(&new.repository, &["rev-parse", "a"]).await, old);
}

#[tokio::test]
async fn missing_work_is_an_error_and_leaves_nothing() {
    let (place, _, workspace) = work().await;
    write(&workspace.folder, "mine.txt", "1").await;
    let was = unsaved(&workspace).await.now.unwrap();
    let (there, new) = elsewhere(&place).await;
    let failed = Git.bring_back(&there, &new, &was, &[]).await.unwrap_err();
    assert_eq!(failed.code(), "saved_work_missing");
    assert!(!there.folder.exists());
    assert_eq!(git(&new.repository, &["branch", "--format=%(refname:short)"]).await.lines().count(), 1);
}

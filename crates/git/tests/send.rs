//! What the user commits and pushes from an app.

use std::{os::unix::fs::PermissionsExt, path::PathBuf};

use huxflux_git::Git;
use huxflux_testkit::version_control::{Place, write};
use huxflux_vcs::{VersionControl, Workspace};
use tokio::fs;

use crate::support::{commit_all, downloaded, from, git, head, place};

/// A workspace of a repository that came from another one.
async fn work() -> (Place<Git>, PathBuf, Workspace) {
    let place = place().await;
    let copy = downloaded(&place).await;
    for (name, value) in
        [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")]
    {
        git(&copy, &["config", name, value]).await;
    }
    let workspace = place.workspace("a");
    Git.create_workspace(&workspace, &from(&copy, "a", None)).await.unwrap();
    (place, copy, workspace)
}

async fn push(workspace: &Workspace) -> &'static str {
    Git.publish(workspace).await.map_or_else(|error| error.code(), |_| "pushed")
}

async fn commit(workspace: &Workspace) -> &'static str {
    Git.commit(workspace, "Work").await.map_or_else(|error| error.code(), |_| "committed")
}

#[tokio::test]
async fn a_push_sends_the_branch_and_can_be_repeated() {
    let (place, _, workspace) = work().await;
    write(&workspace.folder, "new.txt", "1").await;
    let made = Git.commit(&workspace, "Add a file\n\nWith a reason.").await.unwrap();
    assert_eq!(
        git(&workspace.folder, &["log", "-1", "--format=%B"]).await.trim(),
        "Add a file\n\nWith a reason."
    );
    let sent = Git.publish(&workspace).await.unwrap();
    assert_eq!((sent.line.as_deref(), sent.revisions.as_slice()), (Some("a"), [made.clone()].as_slice()));
    assert_eq!(git(&place.repository, &["rev-parse", "a"]).await, made.0);
    assert_eq!(Git.published(&workspace).await.unwrap(), [sent], "it counts as this workspace's work");
    assert_eq!(push(&workspace).await, "pushed");
}

#[tokio::test]
async fn work_of_others_is_never_replaced() {
    let (place, _, workspace) = work().await;
    write(&workspace.folder, "new.txt", "1").await;
    Git.commit(&workspace, "Work").await.unwrap();
    assert_eq!(push(&workspace).await, "pushed");
    git(&place.repository, &["switch", "--quiet", "a"]).await;
    write(&place.repository, "other.txt", "2").await;
    let theirs = commit_all(&place.repository).await;
    git(&place.repository, &["switch", "--quiet", "main"]).await;

    write(&workspace.folder, "new.txt", "3").await;
    Git.commit(&workspace, "More").await.unwrap();
    assert_eq!(push(&workspace).await, "behind");
    git(&workspace.folder, &["commit", "--quiet", "--amend", "--message", "Changed"]).await;
    git(&workspace.folder, &["config", "push.default", "current"]).await;
    assert_eq!(push(&workspace).await, "behind");
    assert_eq!(git(&place.repository, &["rev-parse", "a"]).await, theirs);
}

#[tokio::test]
async fn hooks_do_not_run() {
    let (place, copy, workspace) = work().await;
    let ran = place.repository.with_file_name("ran");
    for name in ["pre-commit", "commit-msg", "post-commit", "pre-push"] {
        let hook = copy.join(".git/hooks").join(name);
        fs::create_dir_all(hook.parent().unwrap()).await.unwrap();
        fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\nexit 1\n", ran.display())).await.unwrap();
        fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).await.unwrap();
    }
    write(&workspace.folder, "new.txt", "1").await;
    assert_eq!((commit(&workspace).await, push(&workspace).await), ("committed", "pushed"));
    assert!(!fs::try_exists(ran).await.unwrap());
}

#[tokio::test]
async fn conflicts_are_never_committed_and_solving_them_ends_the_merge() {
    let (_place, copy, workspace) = work().await;
    let folder = &workspace.folder;
    git(&copy, &["checkout", "--quiet", "main"]).await;
    write(&copy, "edit.txt", "theirs\n").await;
    let theirs = commit_all(&copy).await;
    write(folder, "edit.txt", "mine\n").await;
    let mine = commit_all(folder).await;
    for (start, expected) in [("rebase", "operation_unfinished"), ("merge", "conflicts")] {
        let mut stopped = tokio::process::Command::new("git");
        let stopped = stopped.current_dir(folder).args([start, "--quiet", &theirs]).output().await.unwrap();
        assert!(!stopped.status.success());
        assert_eq!(commit(&workspace).await, expected, "{start}");
        if start == "rebase" {
            git(folder, &["rebase", "--abort"]).await;
        }
        assert_eq!(head(&workspace).await, mine);
    }
    write(folder, "edit.txt", "both\n").await;
    git(folder, &["add", "edit.txt"]).await;
    assert_eq!(commit(&workspace).await, "committed");
    assert_eq!(git(folder, &["log", "-1", "--format=%P"]).await, format!("{mine} {theirs}"));
}

#[tokio::test]
async fn a_push_needs_a_branch_and_somewhere_to_go() {
    let (_place, copy, workspace) = work().await;
    git(&workspace.folder, &["checkout", "--quiet", "--detach"]).await;
    assert_eq!(push(&workspace).await, "no_line");
    git(&workspace.folder, &["switch", "--quiet", "a"]).await;
    git(&copy, &["remote", "add", "me", "/nowhere"]).await;
    git(&copy, &["remote", "add", "you", "/nowhere"]).await;
    git(&copy, &["remote", "remove", "origin"]).await;
    assert_eq!(push(&workspace).await, "no_address", "which one it is, is the user's to say");
    git(&copy, &["remote", "remove", "me"]).await;
    assert_eq!(push(&workspace).await, "push_failed");
}

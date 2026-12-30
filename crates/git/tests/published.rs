//! What a workspace says it published decides which pull requests are its worker's.

use std::path::{Path, PathBuf};

use crate::support::{commit_all, downloaded, from, git, place};
use huxflux_git::Git;
use huxflux_testkit::version_control::{Place, write};
use huxflux_vcs::{VersionControl, Workspace};
use tokio::{fs, process::Command};

struct Work {
    place: Place<Git>,
    /// Workspaces share this one.
    copy: PathBuf,
}

async fn work() -> Work {
    let place = place().await;
    let copy = downloaded(&place).await;
    Work { place, copy }
}

impl Work {
    async fn workspace(&self, name: &str) -> Workspace {
        self.workspace_from(name, None).await
    }

    async fn workspace_from(&self, name: &str, base: Option<&str>) -> Workspace {
        let workspace = self.place.workspace(name);
        Git.create_workspace(&workspace, &from(&self.copy, name, base)).await.unwrap();
        workspace
    }
}

async fn commit(folder: &Path, content: &str) -> String {
    write(folder, "new.txt", content).await;
    commit_all(folder).await
}

/// The lines and their commits.
async fn published(workspace: &Workspace) -> Vec<(String, Vec<String>)> {
    let all = Git.published(workspace).await.unwrap();
    all.into_iter()
        .map(|one| (one.line.unwrap(), one.revisions.into_iter().map(|revision| revision.0).collect()))
        .collect()
}

fn one(line: &str, commits: &[&String]) -> (String, Vec<String>) {
    (line.into(), commits.iter().map(ToString::to_string).collect())
}

#[tokio::test]
async fn every_push_is_known_with_its_name_there() {
    let work = work().await;
    let a = work.workspace("a").await;
    assert_eq!(published(&a).await, []);
    let first = commit(&a.folder, "1").await;
    assert_eq!(published(&a).await, [], "it isn't pushed yet");
    git(&a.folder, &["push", "--quiet", "origin", "a"]).await;
    let second = commit(&a.folder, "2").await;
    git(&a.folder, &["push", "--quiet", "origin", "a", "HEAD:refs/heads/other/name"]).await;
    assert_eq!(published(&a).await, [one("a", &[&second, &first]), one("other/name", &[&second])]);
    let address = Git.published(&a).await.unwrap().remove(0).address;
    assert_eq!(Path::new(&address), work.place.repository);
}

#[tokio::test]
async fn work_split_over_several_branches_is_found_wherever_the_agent_is_now() {
    let work = work().await;
    let a = work.workspace("a").await;
    let one_ = commit(&a.folder, "1").await;
    git(&a.folder, &["switch", "--quiet", "--create", "b"]).await;
    let two = commit(&a.folder, "2").await;
    git(&a.folder, &["switch", "--quiet", "--create", "c", "main"]).await;
    let three = commit(&a.folder, "3").await;
    git(&a.folder, &["push", "--quiet", "origin", "a", "b", "c"]).await;
    let expected = [one("a", &[&one_]), one("b", &[&two]), one("c", &[&three])];
    assert_eq!(published(&a).await, expected);
}

#[tokio::test]
async fn work_that_was_replaced_or_renamed_stays_known() {
    let work = work().await;
    let a = work.workspace("a").await;
    let first = commit(&a.folder, "1").await;
    git(&a.folder, &["push", "--quiet", "origin", "a"]).await;
    git(&a.folder, &["branch", "-m", "b"]).await;
    git(&a.folder, &["reset", "--quiet", "--soft", "HEAD~1"]).await;
    let second = commit(&a.folder, "2").await;
    git(&a.folder, &["push", "--quiet", "--force", "origin", "b:a", "b"]).await;
    assert_eq!(published(&a).await, [one("a", &[&second, &first]), one("b", &[&second])]);
}

#[tokio::test]
async fn others_work_in_the_same_repository_is_left_out() {
    let work = work().await;
    let (a, b) = (work.workspace("a").await, work.workspace("b").await);
    let mine = commit(&a.folder, "1").await;
    git(&a.folder, &["push", "--quiet", "origin", "a"]).await;
    // The user works and pushes too, and the worker looks at it.
    git(&work.place.repository, &["checkout", "--quiet", "--detach"]).await;
    git(&work.copy, &["switch", "--quiet", "--create", "user", "origin/main"]).await;
    commit(&work.copy, "2").await;
    git(&work.copy, &["push", "--quiet", "origin", "user", "HEAD:main"]).await;
    git(&b.folder, &["checkout", "--quiet", "--detach", "user"]).await;
    git(&b.folder, &["merge", "--quiet", "--ff-only", "origin/main"]).await;
    // Someone else pushed, and it was only downloaded here.
    git(&work.place.repository, &["branch", "theirs", "main"]).await;
    git(&b.folder, &["fetch", "--quiet"]).await;
    assert_eq!(published(&a).await, [one("a", &[&mine])]);
    assert_eq!(published(&b).await, []);
}

#[tokio::test]
async fn two_workspaces_on_one_line_both_have_it() {
    let work = work().await;
    let a = work.workspace("a").await;
    let first = commit(&a.folder, "1").await;
    git(&a.folder, &["push", "--quiet", "origin", "a"]).await;
    let b = work.workspace_from("b", Some("a")).await;
    let second = commit(&b.folder, "2").await;
    git(&b.folder, &["push", "--quiet", "origin", "b:a"]).await;
    assert_eq!(published(&a).await, [one("a", &[&first])]);
    assert_eq!(published(&b).await, [one("a", &[&second])]);
}

#[tokio::test]
async fn an_existing_branch_that_is_opened_and_pushed_counts() {
    let work = work().await;
    git(&work.copy, &["switch", "--quiet", "--create", "old", "origin/main"]).await;
    let old = commit(&work.copy, "1").await;
    git(&work.copy, &["switch", "--quiet", "--detach"]).await;
    let a = work.workspace("a").await;
    git(&a.folder, &["switch", "--quiet", "old"]).await;
    git(&a.folder, &["push", "--quiet", "origin", "old"]).await;
    assert_eq!(published(&a).await, [one("old", &[&old])]);
}

#[tokio::test]
async fn work_that_reached_a_line_in_another_way_was_not_published_to_it_here() {
    let work = work().await;
    let a = work.workspace("a").await;
    let mine = commit(&a.folder, "1").await;
    git(&a.folder, &["push", "--quiet", "origin", "a"]).await;
    // Someone else merged it.
    git(&work.place.repository, &["branch", "release", "a"]).await;
    git(&a.folder, &["fetch", "--quiet"]).await;
    assert_eq!(published(&a).await, [one("a", &[&mine])]);

    // The user pushed this long before the worker looked at it.
    git(&work.copy, &["switch", "--quiet", "--create", "old", "origin/main"]).await;
    commit(&work.copy, "2").await;
    let mut push = Command::new("git");
    push.current_dir(&work.copy).args(["push", "--quiet", "origin", "old"]);
    let when = ("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z");
    assert!(push.env(when.0, when.1).status().await.unwrap().success());
    git(&work.copy, &["switch", "--quiet", "--detach"]).await;
    git(&a.folder, &["switch", "--quiet", "old"]).await;
    assert_eq!(published(&a).await, [one("a", &[&mine])]);
}

#[tokio::test]
async fn in_the_users_own_folder_only_later_work_counts() {
    let work = work().await;
    // An hour ago, because Git counts in whole seconds.
    let before = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
    write(&work.copy, "new.txt", "0").await;
    git(&work.copy, &["add", "--all"]).await;
    let mut old = Command::new("git");
    old.current_dir(&work.copy).args(before).args(["commit", "--quiet", "--message", "old"]);
    assert!(old.env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z").status().await.unwrap().success());
    let mut workspace = work.place.workspace("a");
    workspace.folder.clone_from(&work.copy);
    Git.use_folder(&workspace, None).await.unwrap();
    let new = commit(&work.copy, "1").await;
    git(&work.copy, &["push", "--quiet", "origin", "HEAD~1:refs/heads/before", "HEAD:refs/heads/after"])
        .await;
    assert_eq!(published(&workspace).await, [one("after", &[&new])]);
}

#[tokio::test]
async fn a_push_changes_one_of_the_files_to_watch() {
    let work = work().await;
    let a = work.workspace("a").await;
    git(&a.folder, &["switch", "--quiet", "--create", "deep/b"]).await;
    let files = Git.published_files(&a).await.unwrap();
    let logs = work.copy.canonicalize().unwrap().join(".git/logs/refs/remotes");
    for line in ["a", "deep/b"] {
        let log = logs.join("origin").join(line);
        assert!(files.iter().any(|file| file.canonicalize().unwrap_or(file.clone()) == log), "{files:?}");
        assert!(!log.exists());
        git(&a.folder, &["push", "--quiet", "origin", line]).await;
        assert!(log.exists());
    }
    assert!(files.contains(&logs.join("*")), "{files:?}");
}

#[tokio::test]
async fn another_worktree_says_where_it_began() {
    let work = work().await;
    let (a, b) = (work.workspace("a").await, work.workspace("b").await);
    commit(&a.folder, "1").await;
    let beside = a.folder.with_file_name("beside");
    let inside = a.folder.join("inside");
    let from_main = a.folder.with_file_name("main");
    for (place, start) in [(&beside, "HEAD"), (&inside, "main"), (&from_main, "main")] {
        let place = place.to_str().unwrap();
        git(&a.folder, &["worktree", "add", "--quiet", "--detach", place, start]).await;
    }
    let mut others = Git.other_folders(&a).await.unwrap();
    others.sort();
    let mut expected = vec![b.folder.clone(), beside.clone(), inside.clone(), from_main.clone()];
    expected.sort();
    assert_eq!(others, expected);
    for (place, from_here) in [(&beside, true), (&inside, true), (&from_main, false), (&b.folder, false)] {
        let beginning = Git.beginning(&a, place).await.unwrap().unwrap();
        assert_eq!(beginning.from_here, from_here, "{place:?}");
        assert!(beginning.at_ms > 1_000_000_000_000);
    }
    fs::remove_dir_all(&beside).await.unwrap();
    assert_eq!(Git.beginning(&a, &beside).await.unwrap(), None);
}

#[tokio::test]
async fn a_repository_without_an_address_has_nothing_published() {
    let place = place().await;
    let a = place.create("a").await;
    commit(&a.folder, "1").await;
    assert_eq!(Git.published(&a).await.unwrap(), []);
    fs::remove_dir_all(&a.folder).await.unwrap();
    assert_eq!(Git.published(&a).await.unwrap_err().code(), "workspace_missing");
    assert_eq!(Git.published_files(&a).await.unwrap(), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn a_copy_has_published_only_what_it_pushed_itself() {
    let work = work().await;
    let a = work.workspace("a").await;
    commit(&a.folder, "1").await;
    git(&a.folder, &["push", "--quiet", "origin", "a"]).await;
    let second = commit(&a.folder, "2").await;
    Git.save(&a, "one").await.unwrap();
    let b = work.place.workspace("b");
    Git.copy_workspace(&a, "one", &b, Some("b")).await.unwrap();
    assert_eq!(published(&b).await, [], "the pull request of the original stays with it");

    git(&b.folder, &["push", "--quiet", "origin", "b"]).await;
    assert_eq!(published(&b).await, [one("b", &[&second])], "without a commit of its own");
    let third = commit(&b.folder, "3").await;
    git(&b.folder, &["push", "--quiet", "origin", "b"]).await;
    assert_eq!(published(&b).await, [one("b", &[&third, &second])]);
    assert_eq!(published(&a).await.len(), 1);
}

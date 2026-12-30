use std::path::Path;

use crate::support::{commit_all, git, head, place};
use huxflux_git::Git;
use huxflux_kernel::Result;
use huxflux_testkit::version_control::{Place, write};
use huxflux_vcs::{Merge, Merged, Revision, VersionControl, Workspace};
use tokio::fs;

struct Work {
    place: Place<Git>,
    workspace: Workspace,
}

/// A workspace with one commit, and a branch `team` that isn't open anywhere.
async fn work() -> Work {
    let place = place().await;
    git(&place.repository, &["branch", "team"]).await;
    let workspace = place.create("a").await;
    write(&workspace.folder, "mine.txt", "x\n").await;
    commit_all(&workspace.folder).await;
    Work { place, workspace }
}

impl Work {
    async fn merge(&self, into: &str) -> Result<Merged> {
        merge(&self.workspace, into).await
    }

    async fn at(&self, name: &str) -> String {
        git(&self.place.repository, &["rev-parse", name]).await
    }

    /// Someone else adds a commit to `team`.
    async fn others_change(&self, path: &str, content: &str) -> String {
        let folder = self.place.repository.with_file_name("others");
        if !folder.exists() {
            git(&self.place.repository, &["worktree", "add", "--quiet", folder.to_str().unwrap(), "team"])
                .await;
        }
        git(&folder, &["checkout", "--quiet", "--ignore-other-worktrees", "team"]).await;
        write(&folder, path, content).await;
        let commit = commit_all(&folder).await;
        git(&folder, &["checkout", "--quiet", "--detach"]).await;
        commit
    }
}

async fn merge(workspace: &Workspace, into: &str) -> Result<Merged> {
    let merge = Merge { revision: None, into: into.into(), start: None, message: "Merge it".into() };
    Git.merge(workspace, &merge).await
}

fn done(merged: Merged) -> (String, String) {
    match merged {
        Merged::Done { work, result } => (work.0, result.0),
        Merged::Conflicts(paths) => panic!("conflicts in {paths:?}"),
    }
}

async fn files(folder: &Path, revision: &str) -> String {
    git(folder, &["ls-tree", "-r", "--name-only", revision]).await
}

#[tokio::test]
async fn a_line_without_other_work_just_moves_forward() {
    let work = work().await;
    let mine = head(&work.workspace).await;
    assert_eq!(done(work.merge("team").await.unwrap()), (mine.clone(), mine.clone()));
    assert_eq!(work.at("team").await, mine);
    assert_eq!(done(work.merge("team").await.unwrap()), (mine.clone(), mine), "again");
}

#[tokio::test]
async fn work_of_both_sides_is_kept_and_no_workspace_is_touched() {
    let work = work().await;
    let mine = head(&work.workspace).await;
    let theirs = work.others_change("theirs.txt", "y\n").await;
    let (merged, result) = done(work.merge("team").await.unwrap());
    assert_eq!(merged, mine);
    assert_eq!(work.at("team").await, result);
    assert_eq!(work.at("team^1").await, theirs);
    assert_eq!(work.at("team^2").await, mine);
    let all = files(&work.workspace.folder, "team").await;
    assert!(all.contains("mine.txt") && all.contains("theirs.txt"), "{all}");
    assert_eq!(head(&work.workspace).await, mine);
    assert_eq!(git(&work.workspace.folder, &["status", "--porcelain"]).await, "");
    assert_eq!(done(work.merge("team").await.unwrap()).1, result, "again");
}

#[tokio::test]
async fn conflicts_are_named_and_change_nothing() {
    let work = work().await;
    write(&work.workspace.folder, "edit.txt", "mine\n").await;
    write(&work.workspace.folder, "å b.txt", "mine\n").await;
    fs::remove_file(work.workspace.folder.join("keep.txt")).await.unwrap();
    commit_all(&work.workspace.folder).await;
    for (path, content) in [("edit.txt", "theirs\n"), ("å b.txt", "theirs\n"), ("keep.txt", "changed\n")] {
        work.others_change(path, content).await;
    }
    let before = work.at("team").await;
    let conflicts = Merged::Conflicts(["edit.txt", "keep.txt", "å b.txt"].map(Into::into).to_vec());
    assert_eq!(work.merge("team").await.unwrap(), conflicts);
    assert_eq!(work.at("team").await, before);
    assert_eq!(git(&work.workspace.folder, &["status", "--porcelain"]).await, "");
}

/// The user's folder would show the merge as a change that takes it back.
#[tokio::test]
async fn a_line_that_is_open_somewhere_is_left_alone() {
    let work = work().await;
    let before = work.at("main").await;
    let refused = work.merge("main").await.unwrap_err();
    assert_eq!(refused.code(), "line_open");
    assert!(refused.message().contains(work.place.repository.to_str().unwrap()), "{refused}");
    assert_eq!(work.at("main").await, before);
    git(&work.place.repository, &["checkout", "--quiet", "--detach"]).await;
    work.merge("main").await.unwrap();
}

#[tokio::test]
async fn an_interrupted_merge_changes_nothing_and_can_be_repeated() {
    let work = work().await;
    let theirs = work.others_change("theirs.txt", "y\n").await;
    // Whatever stops it, only the last step can be seen. This makes exactly that one fail.
    let lock = work.place.repository.join(".git/refs/heads/team.lock");
    write(&work.place.repository, ".git/refs/heads/team.lock", "").await;
    assert_eq!(work.merge("team").await.unwrap_err().code(), "git_failed");
    assert_eq!(work.at("team").await, theirs);
    fs::remove_file(lock).await.unwrap();
    let (_, result) = done(work.merge("team").await.unwrap());
    assert_eq!(work.at("team").await, result);
}

#[tokio::test]
async fn only_saved_work_from_this_workspace_is_merged() {
    let work = work().await;
    let first = head(&work.workspace).await;
    write(&work.workspace.folder, "later.txt", "x\n").await;
    assert_eq!(work.merge("team").await.unwrap_err().code(), "unsaved_changes");
    commit_all(&work.workspace.folder).await;
    let merge = |revision: &str| Merge {
        revision: Some(Revision(revision.into())),
        into: "team".into(),
        start: None,
        message: "Merge".into(),
    };
    let other = work.place.create("b").await;
    write(&other.folder, "b.txt", "x\n").await;
    let foreign = commit_all(&other.folder).await;
    for unknown in [foreign.as_str(), "HEAD", "--help", "", &"0".repeat(40)] {
        let refused = Git.merge(&work.workspace, &merge(unknown)).await.unwrap_err();
        assert_eq!(refused.code(), "unknown_revision", "{unknown}");
    }
    // Exactly what was checked, although there is more by now.
    assert_eq!(done(Git.merge(&work.workspace, &merge(&first)).await.unwrap()).1, first);
}

#[tokio::test]
async fn a_new_line_begins_where_it_is_told() {
    let work = work().await;
    let start = work.others_change("theirs.txt", "y\n").await;
    let merge = |into: &str, start: Option<&str>| Merge {
        revision: None,
        into: into.into(),
        start: start.map(Into::into),
        message: "Merge".into(),
    };
    let missing = Git.merge(&work.workspace, &merge("new", None)).await.unwrap_err();
    assert_eq!(missing.code(), "line_missing");
    let invalid = Git.merge(&work.workspace, &merge("a..b", Some("team"))).await.unwrap_err();
    assert_eq!(invalid.code(), "invalid_line");
    let (_, result) = done(Git.merge(&work.workspace, &merge("new", Some("team"))).await.unwrap());
    assert_eq!(work.at("new").await, result);
    assert_eq!(work.at("new^1").await, start);
}

/// Git makes no commits for someone it doesn't know, and nobody set up a name on a server.
#[tokio::test]
async fn it_works_where_git_has_no_name_for_the_user() {
    let work = work().await;
    let who = async || git(&work.place.repository, &["log", "-1", "--format=%an <%ae> %s", "team"]).await;
    let set = async |name: &str, email: &str| {
        git(&work.place.repository, &["config", "user.name", name]).await;
        git(&work.place.repository, &["config", "user.email", email]).await;
    };
    set("", "").await;
    work.others_change("theirs.txt", "y\n").await;
    work.merge("team").await.unwrap();
    assert_eq!(who().await, "Huxflux <huxflux@localhost> Merge it");

    set("Someone", "someone@example.com").await;
    work.others_change("theirs.txt", "z\n").await;
    write(&work.workspace.folder, "more.txt", "x\n").await;
    commit_all(&work.workspace.folder).await;
    work.merge("team").await.unwrap();
    assert_eq!(who().await, "Someone <someone@example.com> Merge it");
}

#[tokio::test]
async fn merges_at_the_same_moment_are_both_kept() {
    let work = work().await;
    let other = work.place.create("b").await;
    for round in ["1", "2", "3"] {
        write(&work.workspace.folder, round, "x\n").await;
        write(&other.folder, &format!("b{round}"), "x\n").await;
        let commits = [commit_all(&work.workspace.folder).await, commit_all(&other.folder).await];
        let (first, second) = tokio::join!(work.merge("team"), merge(&other, "team"));
        done(first.unwrap());
        done(second.unwrap());
        for commit in commits {
            git(&other.folder, &["merge-base", "--is-ancestor", &commit, "team"]).await;
        }
    }
}

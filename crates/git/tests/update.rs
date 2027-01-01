//! Bringing the newest work of the branch where a workspace began into it.

use std::path::{Path, PathBuf};

use huxflux_git::Git;
use huxflux_testkit::version_control::{Place, write};
use huxflux_vcs::{NewWorkspace, UpdateWith, UpdatedWork, VersionControl, Workspace};
use tokio::fs;

use crate::support::{commit_all, downloaded, from, git, head, place};

const BOTH: [UpdateWith; 2] = [UpdateWith::Merge, UpdateWith::Rebase];

/// A workspace with one commit, of a repository that came from `place.repository`.
struct Work {
    place: Place<Git>,
    copy: PathBuf,
    workspace: Workspace,
}

async fn work() -> Work {
    let place = place().await;
    let copy = downloaded(&place).await;
    for (name, value) in [("user.name", "Me"), ("user.email", "me@example.com"), ("commit.gpgsign", "false")]
    {
        git(&copy, &["config", name, value]).await;
    }
    let workspace = place.workspace("a");
    Git.create_workspace(&workspace, &from(&copy, "a", None)).await.unwrap();
    write(&workspace.folder, "mine.txt", "mine\n").await;
    git(&workspace.folder, &["add", "--all"]).await;
    let commit = ["commit", "--quiet", "--message", "Mine\n\nWith a reason.", "--author", "Ann <ann@x.com>"];
    git(&workspace.folder, &[&commit[..], &["--date", "1700000000 +0100"]].concat()).await;
    Work { place, copy, workspace }
}

impl Work {
    async fn others_change(&self, path: &str, content: &str) -> String {
        write(&self.place.repository, path, content).await;
        commit_all(&self.place.repository).await
    }

    async fn update(&self, with: UpdateWith) -> UpdatedWork {
        Git.update(&self.workspace, with).await.unwrap()
    }

    async fn refused(&self, with: UpdateWith) -> &'static str {
        Git.update(&self.workspace, with).await.unwrap_err().code()
    }

    async fn changed(&self) -> Vec<String> {
        self.place.changes(&self.workspace).await.into_iter().map(|change| change.path).collect()
    }

    async fn log(&self, format: &str) -> String {
        git(&self.workspace.folder, &["log", "-1", &format!("--format={format}")]).await
    }
}

fn commit_of(updated: UpdatedWork) -> String {
    match updated {
        UpdatedWork::Updated { commit } => commit,
        other => panic!("{other:?}"),
    }
}

async fn read(folder: &Path, path: &str) -> String {
    fs::read_to_string(folder.join(path)).await.unwrap()
}

#[tokio::test]
async fn a_merge_keeps_the_commits_and_a_rebase_makes_them_again() {
    for with in BOTH {
        let work = work().await;
        let mine = head(&work.workspace).await;
        let theirs = work.others_change("theirs.txt", "theirs\n").await;
        let new = commit_of(work.update(with).await);
        assert_eq!(head(&work.workspace).await, new);
        assert_eq!(read(&work.workspace.folder, "theirs.txt").await, "theirs\n");
        assert_eq!(read(&work.workspace.folder, "mine.txt").await, "mine\n");
        assert_eq!(git(&work.workspace.folder, &["status", "--porcelain"]).await, "");
        assert_eq!(git(&work.workspace.folder, &["branch", "--show-current"]).await, "a");
        assert_eq!(work.changed().await, ["mine.txt"], "the work of others isn't a change here");
        if with == UpdateWith::Merge {
            assert_eq!(work.log("%P %an %s").await, format!("{mine} {theirs} Me Merge main into a"));
        } else {
            assert_eq!(work.log("%P %an <%ae> %ad %cn").await.split_once(' ').unwrap().0, theirs);
            let made =
                git(&work.workspace.folder, &["log", "-1", "--date=raw", "--format=%an %ae %ad %cn %B"]);
            assert_eq!(made.await, "Ann ann@x.com 1700000000 +0100 Me Mine\n\nWith a reason.");
        }
        assert_eq!(work.update(with).await, UpdatedWork::UpToDate { commit: new }, "again");
    }
}

#[tokio::test]
async fn conflicts_change_nothing_and_name_the_files() {
    for with in BOTH {
        let work = work().await;
        let mine = head(&work.workspace).await;
        work.others_change("mine.txt", "theirs\n").await;
        assert_eq!(work.update(with).await, UpdatedWork::Conflicts { paths: vec!["mine.txt".into()] });
        assert_eq!(head(&work.workspace).await, mine);
        assert_eq!(read(&work.workspace.folder, "mine.txt").await, "mine\n");
        assert_eq!(git(&work.workspace.folder, &["status", "--porcelain"]).await, "");
    }
}

#[tokio::test]
async fn files_that_are_not_committed_are_never_touched() {
    for with in BOTH {
        let work = work().await;
        work.others_change("theirs.txt", "theirs\n").await;
        write(&work.workspace.folder, "theirs.txt", "not saved\n").await;
        assert_eq!(work.refused(with).await, "unsaved_changes");
        fs::remove_file(work.workspace.folder.join("theirs.txt")).await.unwrap();
        let mine = head(&work.workspace).await;
        write(&work.workspace.folder, "mine.txt", "more\n").await;
        assert_eq!(work.refused(with).await, "unsaved_changes");
        assert_eq!(read(&work.workspace.folder, "mine.txt").await, "more\n");
        assert_eq!(head(&work.workspace).await, mine);
    }
}

#[tokio::test]
async fn work_without_commits_of_its_own_just_moves_forward() {
    for with in BOTH {
        let work = work().await;
        let workspace = work.place.workspace("b");
        Git.create_workspace(&workspace, &from(&work.copy, "b", None)).await.unwrap();
        let theirs = work.others_change("theirs.txt", "theirs\n").await;
        assert_eq!(Git.update(&workspace, with).await.unwrap(), UpdatedWork::Updated { commit: theirs });
        Git.remove_workspace(&workspace, false).await.unwrap();
        assert_eq!(git(&work.copy, &["branch", "--list", "b"]).await, "", "nothing was ever done on it");
    }
}

#[tokio::test]
async fn what_others_have_already_is_not_made_again() {
    let work = work().await;
    let first = head(&work.workspace).await;
    write(&work.workspace.folder, "second.txt", "2\n").await;
    commit_all(&work.workspace.folder).await;
    work.others_change("theirs.txt", "theirs\n").await;
    git(&work.place.repository, &["fetch", "--quiet", work.copy.to_str().unwrap(), "a"]).await;
    git(&work.place.repository, &["cherry-pick", &first]).await;
    let theirs = git(&work.place.repository, &["rev-parse", "HEAD"]).await;
    commit_of(work.update(UpdateWith::Rebase).await);
    assert_eq!(work.log("%P").await, theirs, "only the second commit is left");
    assert_eq!(work.changed().await, ["second.txt"]);
}

#[tokio::test]
async fn a_rebase_replaces_what_was_pushed_but_never_the_work_of_others() {
    let work = work().await;
    Git.publish(&work.workspace).await.unwrap();
    for name in ["one", "two"] {
        work.others_change(name, "theirs\n").await;
        commit_of(work.update(UpdateWith::Rebase).await);
    }
    let sent = Git.publish(&work.workspace).await.unwrap();
    assert_eq!(git(&work.place.repository, &["rev-parse", "a"]).await, head(&work.workspace).await);
    assert_eq!(Git.published(&work.workspace).await.unwrap()[0].revisions[0], sent.revisions[0]);

    git(&work.place.repository, &["switch", "--quiet", "a"]).await;
    let theirs = work.others_change("on-the-branch.txt", "theirs\n").await;
    git(&work.place.repository, &["switch", "--quiet", "main"]).await;
    work.others_change("three", "theirs\n").await;
    // Once without having seen the new commit, and once after it was fetched.
    commit_of(work.update(UpdateWith::Rebase).await);
    assert_eq!(Git.publish(&work.workspace).await.unwrap_err().code(), "behind");
    git(&work.copy, &["fetch", "--quiet"]).await;
    assert_eq!(Git.publish(&work.workspace).await.unwrap_err().code(), "behind");
    assert_eq!(git(&work.place.repository, &["rev-parse", "a"]).await, theirs);
}

#[tokio::test]
async fn a_merge_is_pushed_and_counts_as_work_from_here() {
    let work = work().await;
    Git.publish(&work.workspace).await.unwrap();
    work.others_change("theirs.txt", "theirs\n").await;
    let new = commit_of(work.update(UpdateWith::Merge).await);
    Git.publish(&work.workspace).await.unwrap();
    let published = Git.published(&work.workspace).await.unwrap();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].revisions[0].0, new);
}

#[tokio::test]
async fn it_follows_the_branch_where_the_work_began() {
    let work = work().await;
    git(&work.copy, &["remote", "add", "upstream", work.place.repository.to_str().unwrap()]).await;
    git(&work.place.repository, &["branch", "next"]).await;
    Git.fetch(&work.copy, Some("upstream/next")).await.unwrap();
    let workspace = work.place.workspace("b");
    Git.create_workspace(&workspace, &from(&work.copy, "b", Some("upstream/next"))).await.unwrap();
    work.others_change("on-main.txt", "x\n").await;
    git(&work.place.repository, &["switch", "--quiet", "next"]).await;
    let next = work.others_change("on-next.txt", "x\n").await;
    let updated = Git.update(&workspace, UpdateWith::Merge).await.unwrap();
    assert_eq!(updated, UpdatedWork::Updated { commit: next });
}

#[tokio::test]
async fn what_can_not_be_updated_says_why() {
    let work = work().await;
    let commit = git(&work.copy, &["rev-parse", "HEAD"]).await;
    let workspace = work.place.workspace("b");
    let new = NewWorkspace { base: Some(commit), ..from(&work.copy, "b", None) };
    Git.create_workspace(&workspace, &new).await.unwrap();
    assert_eq!(Git.update(&workspace, UpdateWith::Merge).await.unwrap_err().code(), "no_base");

    let mine = head(&work.workspace).await;
    write(&work.workspace.folder, "mine.txt", "other\n").await;
    let other = commit_all(&work.workspace.folder).await;
    git(&work.workspace.folder, &["reset", "--quiet", "--hard", &mine]).await;
    write(&work.workspace.folder, "mine.txt", "third\n").await;
    commit_all(&work.workspace.folder).await;
    let mut stopped = tokio::process::Command::new("git");
    let stopped =
        stopped.current_dir(&work.workspace.folder).args(["rebase", &other]).output().await.unwrap();
    assert!(!stopped.status.success());
    assert_eq!(work.refused(UpdateWith::Merge).await, "operation_unfinished");
    git(&work.workspace.folder, &["rebase", "--abort"]).await;

    fs::rename(&work.place.repository, work.place.repository.with_file_name("away")).await.unwrap();
    assert_eq!(work.refused(UpdateWith::Merge).await, "repository_unreachable");
}

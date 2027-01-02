//! An app that shows a workspace always gets the same list as reading everything again would give.

use std::{path::PathBuf, time::Duration};

use crate::support::{Machine, SOON, git, wait_while, with_repository};
use huxflux_agents::NewAgent;
use huxflux_git::Git;
use huxflux_kernel::{AgentId, WorkspaceId};
use huxflux_policy::Caller;
use huxflux_protocol::Change;
use huxflux_vcs::{VersionControl, Workspace};
use huxflux_watcher::Watcher;
use huxflux_web::Web;
use huxflux_workspaces::{
    ChangedFiles, Showing, Viewers, WorkspaceState, changed_files, read_changes, remove_workspace,
};
use tokio::{
    fs,
    time::{Instant, sleep, timeout},
};

struct Work {
    machine: Machine,
    repository: PathBuf,
    agent: AgentId,
    id: WorkspaceId,
    folder: PathBuf,
    viewers: Viewers,
}

async fn work() -> Work {
    let (machine, repository, id) = with_repository().await;
    let agent = machine.try_create(NewAgent { repository: Some(id), ..machine.new_agent() }).await;
    let ready = wait_while(&machine, agent, WorkspaceState::Preparing).await;
    let viewers = Viewers::new(Duration::ZERO);
    Work { machine, repository, agent, id: ready.id, folder: ready.folder.unwrap().into(), viewers }
}

impl Work {
    async fn show(&self) -> Showing {
        self.viewers.show(&Web::new(self.machine.hub.store.clone()), vec![self.id]).await.unwrap()
    }

    async fn list(&self) -> ChangedFiles {
        let id = self.id;
        self.machine.hub.read(move |connection| changed_files(connection, id)).await
    }

    async fn paths(&self) -> Vec<String> {
        self.list().await.files.into_iter().map(|change| change.path).collect()
    }

    async fn until(&self, what: &str, is_right: impl Fn(&ChangedFiles) -> bool) -> Duration {
        let start = Instant::now();
        let waiting = async {
            while !is_right(&self.list().await) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        assert!(timeout(SOON, waiting).await.is_ok(), "{what}: {:?}", self.list().await);
        start.elapsed()
    }

    /// Everything, read by the version control system itself.
    async fn truth(&self) -> Vec<Change> {
        let notes = self.machine.setup.home.join("notes").join(self.id.to_string());
        let workspace = Workspace { folder: self.folder.clone(), notes };
        let base = Git.state(&workspace).await.unwrap().base;
        Git.changes(&workspace, &base, None).await.unwrap()
    }

    async fn until_true(&self, what: &str) {
        let truth = self.truth().await;
        self.until(what, |list| list.reading.failure.is_none() && list.files == truth).await;
        // Reading every few seconds would hide mistakes in watching.
        let can_watch = self.machine.setup.watcher.folders() > 0;
        assert_eq!(self.list().await.reading.delayed.is_none(), can_watch, "{what}");
    }

    async fn write(&self, path: &str, content: &str) {
        let file = self.folder.join(path);
        fs::create_dir_all(file.parent().unwrap()).await.unwrap();
        fs::write(file, content).await.unwrap();
    }

    async fn git(&self, arguments: &str) {
        git(&self.folder, &arguments.split(' ').collect::<Vec<_>>()).await;
    }
}

#[tokio::test]
async fn the_list_is_right_after_every_kind_of_change() {
    let work = work().await;
    let _showing = work.show().await;
    work.until("read once", |list| list.reading.read_at_ms.is_some()).await;
    work.write("a/b.txt", "1\n2\n3\n4\n").await;
    work.write("a-b.txt", "1\n").await;
    work.until_true("two names that differ in one character").await;
    assert_eq!(work.paths().await, ["a-b.txt", "a/b.txt"]);
    work.write("a.txt", "a\nmore\n").await;
    work.until_true("edited").await;
    work.git("add --all").await;
    work.git("commit --quiet --message one").await;
    work.until_true("committed").await;
    work.git("mv a c").await;
    work.until_true("a folder that moved").await;
    work.git("mv a.txt renamed.txt").await;
    work.until_true("renamed").await;
    work.write("renamed.txt", "something else entirely\nand more of it\n").await;
    work.until_true("no longer similar enough").await;
    work.write("renamed.txt", "a\nmore\n").await;
    work.until_true("similar again").await;
    work.write("a.txt", "back\n").await;
    work.until_true("the old name is used again").await;
    fs::remove_file(work.folder.join("a.txt")).await.unwrap();
    work.write("a.txt/inside", "x\n").await;
    work.until_true("a folder instead of a file").await;
    work.write(".gitignore", "out/\nc/\nskip/\n").await;
    work.write("out/deep/x", "x").await;
    work.write("skip/deep/x", "x").await;
    work.until_true("new rules").await;
    work.git("add --force out/deep/x").await;
    work.until_true("tracked in an ignored folder").await;
    work.write("out/deep/x", "x\ny\n").await;
    work.until_true("edited in an ignored folder").await;
    work.write(".gitignore", "").await;
    work.write("out/y", "x").await;
    work.until_true("no rules").await;
    work.write("skip/deep/later", "x").await;
    work.until_true("in a folder that was ignored").await;
    work.git("stash --quiet --include-untracked").await;
    work.until_true("put away").await;
    work.git("reset --quiet --hard main").await;
    work.until_true("started over").await;
    assert_eq!(work.paths().await, [""; 0]);
    work.write("c", "x").await;
    work.git("add c").await;
    work.git("commit --quiet --message two").await;
    let line = git(&work.folder, &["branch", "--show-current"]).await;
    git(&work.repository, &["merge", "--quiet", "--ff-only", &line]).await;
    work.until_true("the base has the work now").await;
}

/// Today nothing appears until the agent takes a break.
#[tokio::test]
async fn changes_appear_while_an_agent_keeps_writing() {
    let work = work().await;
    let _showing = work.show().await;
    work.until("read once", |list| list.reading.read_at_ms.is_some()).await;
    let folder = work.folder.clone();
    let writing = tokio::spawn(async move {
        for number in 0..100_000 {
            fs::write(folder.join("log.txt"), "x\n".repeat(number)).await.unwrap();
            sleep(Duration::from_millis(20)).await;
        }
    });
    work.until("while it writes", |list| !list.files.is_empty()).await;
    let first = work.list().await.files;
    work.until("and again", |list| list.files != first).await;
    assert!(!writing.is_finished());
    writing.abort();
    writing.await.unwrap_err();
    work.until_true("afterwards").await;
}

#[tokio::test]
async fn a_change_is_shown_soon() {
    let work = work().await;
    let _showing = work.show().await;
    work.until("read once", |list| list.reading.read_at_ms.is_some()).await;
    let (before, id) = (work.list().await.reading.read_at_ms, work.id);
    sleep(Duration::from_millis(2)).await;
    work.machine.hub.write(move |tx| read_changes(tx, Caller::User, id)).await.unwrap();
    work.until("asked, with nothing new", |list| list.reading.read_at_ms > before).await;
    let mut times = Vec::new();
    for number in 1..=5 {
        work.write(&number.to_string(), "x").await;
        times.push(work.until("one more", |list| list.files.len() == number).await);
    }
    // Other tests keep this computer busy, so only the best try counts.
    assert!(times.iter().min().unwrap() < &Duration::from_millis(500), "{times:?}");
}

#[tokio::test]
async fn files_are_watched_only_while_an_app_shows_them() {
    let mut work = work().await;
    let watcher = work.machine.setup.watcher.clone();
    for name in ["a", "b", "c", "d", "e"] {
        work.write(&format!("{name}/x"), "x").await;
    }
    let (one, two) = (work.show().await, work.show().await);
    work.until_true("shown").await;
    let many = watcher.folders();
    // A Mac watches all folders together.
    let of_work = if cfg!(target_os = "linux") { 6 } else { 1 };
    assert!(many >= of_work, "{many}");
    drop(one);
    work.write("a/y", "x").await;
    work.until_true("still shown by the other").await;

    work.machine.restart().await;
    work.write("b/y", "x").await;
    work.until_true("continues by itself").await;
    drop(two);
    let released = async {
        while watcher.folders() + of_work > many {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, released).await.unwrap();
    let before = work.list().await;
    work.write("c/y", "x").await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!(work.list().await, before);
    let id = work.id;
    work.machine.hub.write(move |tx| read_changes(tx, Caller::User, id)).await.unwrap();
    work.until_true("read because someone asked").await;
}

#[tokio::test]
async fn a_failed_read_keeps_the_list_and_says_why() {
    let mut work = work().await;
    work.machine.setup.read_again = Duration::from_millis(100);
    work.machine.restart().await;
    let _showing = work.show().await;
    work.write("new.txt", "x").await;
    work.until_true("before").await;
    let elsewhere = work.folder.with_file_name("elsewhere");
    fs::rename(&work.folder, &elsewhere).await.unwrap();
    work.until("gone", |list| list.reading.failure.is_some()).await;
    let list = work.list().await;
    assert_eq!(list.reading.failure.unwrap().code, "workspace_missing");
    assert_eq!(list.files.len(), 1);
    fs::rename(&elsewhere, &work.folder).await.unwrap();
    work.write("more.txt", "x").await;
    work.until_true("back").await;
}

#[tokio::test]
async fn without_watching_the_files_are_read_now_and_then_and_the_user_is_told() {
    let mut work = work().await;
    work.machine.setup.watcher = Watcher::unavailable();
    work.machine.setup.read_again = Duration::from_millis(100);
    work.machine.restart().await;
    let _showing = work.show().await;
    work.until("told", |list| list.reading.delayed.is_some()).await;
    work.write("new.txt", "x").await;
    work.until_true("later").await;
    assert_eq!(work.list().await.reading.delayed.unwrap().code, "cannot_watch");
}

#[tokio::test]
async fn changes_while_the_hub_is_away_arrive_later() {
    let mut work = work().await;
    let _showing = work.show().await;
    work.write("one", "x").await;
    work.until_true("before").await;
    work.machine.cut().await;
    for number in 0..5 {
        work.write("one", &"x\n".repeat(number)).await;
        work.write(&format!("more/{number}"), "x").await;
        sleep(Duration::from_millis(150)).await;
    }
    fs::remove_file(work.folder.join("one")).await.unwrap();
    work.machine.reconnect();
    work.until_true("after").await;
}

#[tokio::test]
async fn a_removed_workspace_has_no_list_and_no_watch() {
    let work = work().await;
    let _showing = work.show().await;
    work.write("one", "x").await;
    work.until_true("before").await;
    let id = work.id;
    work.machine.hub.write(move |tx| remove_workspace(tx, Caller::User, id, true)).await.unwrap();
    wait_while(&work.machine, work.agent, WorkspaceState::Removing).await;
    assert_eq!(work.list().await, ChangedFiles::default());
    let watcher = &work.machine.setup.watcher;
    let released = async {
        while watcher.folders() > 0 {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, released).await.unwrap();
}

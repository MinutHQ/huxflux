//! The user's apps show which branch an agent is on, whoever changed it and whenever that was.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a failed test should stop here"
)]

mod support;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use huxflux_agents::NewAgent;
use huxflux_kernel::AgentId;
use huxflux_watcher::Watcher;
use huxflux_workspaces::WorkspaceState;
use support::{Machine, SOON, add, git, remove, repository, wait_while, with_repository, workspace_of};
use tokio::{
    fs,
    process::Command,
    time::{sleep, timeout},
};

huxflux_testkit::fake_agent!();

struct Work {
    machine: Machine,
    repository: PathBuf,
    agent: AgentId,
    folder: PathBuf,
}

async fn work(direct: bool) -> Work {
    let (machine, repository, id) = with_repository().await;
    let new = NewAgent { repository: Some(id), direct, ..machine.new_agent() };
    let agent = machine.try_create(new).await;
    let ready = wait_while(&machine, agent, WorkspaceState::Preparing).await;
    Work { machine, repository, agent, folder: ready.folder.unwrap().into() }
}

impl Work {
    async fn line(&self) -> Option<String> {
        workspace_of(&self.machine, self.agent).await.line
    }

    async fn until(&self, line: Option<&str>, operation: Option<&str>) -> Duration {
        let start = Instant::now();
        let waiting = async {
            loop {
                let now = workspace_of(&self.machine, self.agent).await;
                if (now.line.as_deref(), now.operation.as_deref()) == (line, operation) {
                    return start.elapsed();
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        let Ok(time) = timeout(SOON, waiting).await else {
            panic!("{:?}, not {line:?} {operation:?}", self.line().await);
        };
        time
    }

    async fn line_changes(&self) -> usize {
        let id = workspace_of(&self.machine, self.agent).await.id;
        let events = self.machine.hub.events_about(&format!("workspace:{id}")).await;
        events.iter().filter(|kind| *kind == "workspace.line_changed").count()
    }
}

async fn change(folder: &Path, content: &str) {
    fs::write(folder.join("a.txt"), content).await.unwrap();
    git(folder, &["commit", "--quiet", "--all", "--message", content]).await;
}

#[tokio::test]
async fn a_branch_that_is_renamed_or_left_is_followed() {
    let work = work(false).await;
    let first = work.line().await.unwrap();
    // The agent is idle all the time.
    git(&work.folder, &["branch", "-m", "inside"]).await;
    work.until(Some("inside"), None).await;
    git(&work.repository, &["branch", "-m", "inside", "outside"]).await;
    work.until(Some("outside"), None).await;
    git(&work.folder, &["switch", "--quiet", "--create", &first]).await;
    work.until(Some(&first), None).await;
    git(&work.folder, &["checkout", "--quiet", "--detach"]).await;
    work.until(None, None).await;
    git(&work.folder, &["switch", "--quiet", "outside"]).await;
    work.until(Some("outside"), None).await;
}

#[tokio::test]
async fn a_change_is_shown_soon() {
    let work = work(false).await;
    let mut times = Vec::new();
    for name in ["a", "b", "c", "d", "e"] {
        git(&work.folder, &["branch", "-m", name]).await;
        times.push(work.until(Some(name), None).await);
    }
    // Other tests keep this computer busy, so only the best try counts.
    assert!(times.iter().min().unwrap() < &Duration::from_millis(500), "{times:?}");
}

#[tokio::test]
async fn a_rebase_keeps_the_branch_and_says_so() {
    let work = work(false).await;
    git(&work.folder, &["branch", "-m", "mine"]).await;
    change(&work.folder, "mine").await;
    change(&work.repository, "theirs").await;
    work.until(Some("mine"), None).await;
    let before = work.line_changes().await;
    let mut rebase = Command::new("git");
    rebase.current_dir(&work.folder).args(["-c", "user.name=T", "-c", "user.email=t@example.com"]);
    assert!(!rebase.args(["rebase", "main"]).output().await.unwrap().status.success());
    work.until(Some("mine"), Some("rebase")).await;
    git(&work.folder, &["rebase", "--abort"]).await;
    work.until(Some("mine"), None).await;
    assert_eq!(work.line_changes().await, before + 2, "it was never shown without a branch");
}

/// Git does the two steps in this order for `rebase --apply`, with other work in between.
#[tokio::test]
async fn a_rebase_that_starts_slowly_is_still_recognised() {
    let work = work(false).await;
    let own = PathBuf::from(git(&work.folder, &["rev-parse", "--absolute-git-dir"]).await);
    git(&work.folder, &["checkout", "--quiet", "--detach"]).await;
    work.until(None, None).await;
    fs::create_dir(own.join("rebase-apply")).await.unwrap();
    sleep(Duration::from_millis(300)).await;
    fs::write(own.join("rebase-apply/head-name"), "refs/heads/mine\n").await.unwrap();
    work.until(Some("mine"), Some("rebase")).await;
    fs::remove_dir_all(own.join("rebase-apply")).await.unwrap();
    work.until(None, None).await;
}

/// The second change comes at every moment while the first is being handled.
#[tokio::test]
async fn no_change_is_missed_while_another_is_read() {
    let work = work(false).await;
    for moment in (30..90).step_by(2) {
        git(&work.folder, &["branch", "-m", &format!("first-{moment}")]).await;
        sleep(Duration::from_millis(moment)).await;
        let second = format!("second-{moment}");
        git(&work.folder, &["branch", "-m", &second]).await;
        work.until(Some(&second), None).await;
    }
}

#[tokio::test]
async fn a_change_while_the_hub_is_away_arrives_later() {
    let mut work = work(false).await;
    work.machine.cut().await;
    git(&work.folder, &["branch", "-m", "away"]).await;
    sleep(Duration::from_millis(300)).await;
    git(&work.folder, &["branch", "-m", "home"]).await;
    work.machine.reconnect();
    work.until(Some("home"), None).await;
}

#[tokio::test]
async fn a_change_while_the_runner_is_off_is_found_once() {
    let mut work = work(false).await;
    let before = work.line_changes().await;
    work.machine.shut_down().await;
    git(&work.folder, &["branch", "-m", "off"]).await;
    work.machine.start_again();
    work.until(Some("off"), None).await;
    work.machine.restart().await;
    // Something later shows that the restart reported nothing.
    git(&work.folder, &["branch", "-m", "on"]).await;
    work.until(Some("on"), None).await;
    assert_eq!(work.line_changes().await, before + 2);
}

#[tokio::test]
async fn the_users_own_folder_is_followed_too() {
    let work = work(true).await;
    assert_eq!(work.line().await.as_deref(), Some("main"));
    git(&work.folder, &["switch", "--quiet", "--create", "idea"]).await;
    work.until(Some("idea"), None).await;

    // Deleted and downloaded again, at the same place.
    fs::remove_dir_all(&work.folder).await.unwrap();
    sleep(Duration::from_millis(300)).await;
    assert_eq!(work.line().await.as_deref(), Some("idea"), "a failed read is not a change");
    repository(work.folder.clone()).await;
    work.until(Some("main"), None).await;
    git(&work.folder, &["branch", "-m", "again"]).await;
    work.until(Some("again"), None).await;
}

#[tokio::test]
async fn a_removed_workspace_is_no_longer_watched() {
    let work = work(false).await;
    let watcher = work.machine.setup.watcher.clone();
    let watching = async {
        while watcher.folders() == 0 {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, watching).await.unwrap();
    fs::write(work.folder.join("new.txt"), "work").await.unwrap();
    assert_eq!(remove(&work.machine, work.agent, false).await.state, WorkspaceState::Ready);
    git(&work.folder, &["branch", "-m", "kept"]).await;
    work.until(Some("kept"), None).await;

    assert_eq!(remove(&work.machine, work.agent, true).await.state, WorkspaceState::Removed);
    let released = async {
        while watcher.folders() > 0 {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, released).await.unwrap();
    assert_eq!(work.line().await.as_deref(), Some("kept"));
}

#[tokio::test]
async fn a_plain_folder_has_no_line() {
    let machine = Machine::start("", |_| {}).await;
    let folder = machine.files.path().join("notes");
    fs::create_dir(&folder).await.unwrap();
    let repository = Some(add(&machine, &folder).await);
    let agent = machine.try_create(NewAgent { repository, ..machine.new_agent() }).await;
    assert_ne!(workspace_of(&machine, agent).await.line, None, "one was asked for");
    let ready = wait_while(&machine, agent, WorkspaceState::Preparing).await;
    assert_eq!((ready.state, ready.line, ready.operation), (WorkspaceState::Ready, None, None));
    assert_eq!(machine.setup.watcher.folders(), 0);
}

#[tokio::test]
async fn without_watching_the_line_is_read_now_and_then() {
    let mut work = work(false).await;
    work.machine.setup.watcher = Watcher::unavailable();
    work.machine.restart().await;
    sleep(Duration::from_millis(300)).await;
    git(&work.folder, &["branch", "-m", "unseen"]).await;
    work.until(Some("unseen"), None).await;
}

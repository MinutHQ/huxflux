//! The hub finds a worker's pull requests by what the worker's machine says it published.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::support::{Machine, SOON, git, wait_while, with_repository, workspace_of};
use huxflux_agents::{Activity, Delivery, NewAgent};
use huxflux_kernel::{AgentId, RepositoryId};
use huxflux_watcher::Watcher;
use huxflux_workspaces::{Work, WorkspaceState, work_in};
use tokio::{
    fs,
    process::Command,
    time::{sleep, timeout},
};

struct Place {
    machine: Machine,
    origin: PathBuf,
    repository: RepositoryId,
}

struct Worker {
    agent: AgentId,
    folder: PathBuf,
}

async fn place() -> Place {
    let (machine, folder, repository) = with_repository().await;
    let origin = machine.files.path().join("origin");
    git(&folder, &["clone", "--quiet", "--bare", ".", origin.to_str().unwrap()]).await;
    git(&folder, &["remote", "add", "origin", origin.to_str().unwrap()]).await;
    Place { machine, origin, repository }
}

impl Place {
    async fn worker(&self) -> Worker {
        let new = NewAgent { repository: Some(self.repository), ..self.machine.new_agent() };
        let agent = self.machine.try_create(new).await;
        let ready = wait_while(&self.machine, agent, WorkspaceState::Preparing).await;
        Worker { agent, folder: ready.folder.unwrap().into() }
    }

    async fn work(&self, worker: &Worker) -> Work {
        let id = workspace_of(&self.machine, worker.agent).await.id;
        self.machine.hub.read(move |connection| work_in(connection, id)).await
    }

    /// The names of the lines that were published, in any order.
    async fn until_published(&self, worker: &Worker, lines: &[&str]) {
        let mut now = Vec::new();
        let waiting = async {
            loop {
                now = self.work(worker).await.published.into_iter().filter_map(|one| one.line).collect();
                if now == lines {
                    return;
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        assert!(timeout(SOON, waiting).await.is_ok(), "{:?}, not {lines:?}", self.work(worker).await);
    }

    /// The agent works until `finish`.
    async fn begin(&self, worker: &Worker) {
        self.machine.say(worker.agent, "say busy\nwait").await;
        self.machine.until_texts(worker.agent, &["say busy\nwait", "busy"]).await;
    }

    async fn finish(&self, worker: &Worker) {
        self.machine.send(worker.agent, "go", Delivery::ThisTurn).await;
        self.machine.until_activity(worker.agent, Activity::Idle).await;
    }
}

async fn commit(folder: &Path, content: &str) -> String {
    fs::write(folder.join("a.txt"), content).await.unwrap();
    git(folder, &["commit", "--quiet", "--all", "--message", content]).await;
    git(folder, &["rev-parse", "HEAD"]).await
}

async fn push(folder: &Path, name: &str) {
    git(folder, &["push", "--quiet", "origin", &format!("HEAD:refs/heads/{name}")]).await;
}

async fn worktree(from: &Path, name: &str, start: &str) -> PathBuf {
    let folder = from.with_file_name(name);
    git(from, &["worktree", "add", "--quiet", "-b", name, folder.to_str().unwrap(), start]).await;
    folder
}

/// The agent is idle all the time, so only the files can tell.
#[tokio::test]
async fn a_push_is_reported_at_once() {
    let place = place().await;
    let worker = place.worker().await;
    git(&worker.folder, &["switch", "--quiet", "--create", "deep/one"]).await;
    let commit = commit(&worker.folder, "1").await;
    push(&worker.folder, "deep/one").await;
    place.until_published(&worker, &["deep/one"]).await;
    let published = place.work(&worker).await.published.remove(0);
    assert_eq!(
        (published.address.as_ref(), published.commits),
        (place.origin.to_str().unwrap(), vec![commit])
    );
}

#[tokio::test]
async fn a_new_address_is_noticed_too() {
    let place = place().await;
    let worker = place.worker().await;
    git(&worker.folder, &["branch", "-m", "one"]).await;
    commit(&worker.folder, "1").await;
    push(&worker.folder, "one").await;
    place.until_published(&worker, &["one"]).await;
    let fork = place.machine.files.path().join("fork");
    git(&worker.folder, &["clone", "--quiet", "--bare", ".", fork.to_str().unwrap()]).await;
    git(&worker.folder, &["remote", "add", "fork", fork.to_str().unwrap()]).await;
    commit(&worker.folder, "2").await;
    git(&worker.folder, &["push", "--quiet", "fork", "one"]).await;
    place.until_published(&worker, &["one", "one"]).await;
}

#[tokio::test]
async fn a_push_under_another_name_is_known_when_the_turn_ends() {
    let place = place().await;
    let worker = place.worker().await;
    place.begin(&worker).await;
    commit(&worker.folder, "1").await;
    push(&worker.folder, "part-1").await;
    commit(&worker.folder, "2").await;
    push(&worker.folder, "part-2").await;
    place.finish(&worker).await;
    place.until_published(&worker, &["part-1", "part-2"]).await;
}

#[tokio::test]
async fn a_push_while_the_runner_is_off_is_found_once() {
    let mut place = place().await;
    let worker = place.worker().await;
    git(&worker.folder, &["branch", "-m", "one"]).await;
    commit(&worker.folder, "1").await;
    place.machine.shut_down().await;
    push(&worker.folder, "one").await;
    place.machine.start_again();
    place.until_published(&worker, &["one"]).await;
    place.machine.restart().await;
    commit(&worker.folder, "2").await;
    push(&worker.folder, "one").await;
    let waiting = async {
        while place.work(&worker).await.published[0].commits.len() < 2 {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap();
    let id = workspace_of(&place.machine, worker.agent).await.id;
    let events = place.machine.hub.events_about(&format!("workspace:{id}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "workspace.published").count(), 2);
}

#[tokio::test]
async fn work_in_a_worktree_that_the_agent_made_is_its_own() {
    let mut place = place().await;
    let worker = place.worker().await;
    place.begin(&worker).await;
    let extra = worktree(&worker.folder, "extra", "main").await;
    place.finish(&worker).await;
    commit(&extra, "1").await;
    push(&extra, "extra").await;
    place.until_published(&worker, &["extra"]).await;
    assert!(place.work(&worker).await.lines.contains(&"extra".to_owned()));

    // It is remembered, and may disappear.
    place.machine.restart().await;
    git(&extra, &["branch", "-m", "later"]).await;
    commit(&extra, "2").await;
    push(&extra, "later").await;
    place.until_published(&worker, &["extra", "later"]).await;
    git(&worker.folder, &["worktree", "remove", "--force", extra.to_str().unwrap()]).await;
    git(&worker.folder, &["branch", "-m", "own"]).await;
    commit(&worker.folder, "3").await;
    push(&worker.folder, "own").await;
    place.until_published(&worker, &["extra", "later", "own"]).await;
}

#[tokio::test]
async fn a_worktree_belongs_to_the_worker_whose_work_it_started_from() {
    let place = place().await;
    let (a, b) = (place.worker().await, place.worker().await);
    place.begin(&a).await;
    place.begin(&b).await;
    commit(&b.folder, "1").await;
    let extra = worktree(&b.folder, "extra", "HEAD").await;
    let unclear = worktree(&b.folder, "unclear", "main").await;
    place.finish(&a).await;
    place.finish(&b).await;
    // Made while nobody worked, so by the user. Much later, because Git counts in whole seconds.
    let users = b.folder.with_file_name("users");
    let mut add = Command::new("git");
    add.current_dir(&b.folder).args(["worktree", "add", "--quiet", "-b", "users"]).arg(&users);
    let who = [("GIT_COMMITTER_NAME", "T"), ("GIT_COMMITTER_EMAIL", "t@example.com")];
    add.envs(who).env("GIT_COMMITTER_DATE", "2090-01-01T00:00:00Z");
    assert!(add.status().await.unwrap().success());
    for (folder, name) in [(&extra, "extra"), (&unclear, "unclear"), (&users, "users")] {
        commit(folder, name).await;
        push(folder, name).await;
    }
    place.until_published(&b, &["extra"]).await;
    for worker in [&a, &b] {
        git(&worker.folder, &["branch", "-m", if worker.agent == a.agent { "a" } else { "b" }]).await;
        commit(&worker.folder, "last").await;
    }
    push(&a.folder, "a").await;
    push(&b.folder, "b").await;
    place.until_published(&a, &["a"]).await;
    place.until_published(&b, &["b", "extra"]).await;
}

#[tokio::test]
async fn without_watching_it_is_read_now_and_then() {
    let mut place = place().await;
    let worker = place.worker().await;
    place.machine.setup.watcher = Watcher::unavailable();
    place.machine.setup.read_again = Duration::from_millis(100);
    place.machine.restart().await;
    git(&worker.folder, &["branch", "-m", "one"]).await;
    commit(&worker.folder, "1").await;
    push(&worker.folder, "one").await;
    place.until_published(&worker, &["one"]).await;
}

/// Which file shows a push depends on the line, which changes at every moment while the last change is handled.
#[tokio::test]
async fn no_push_is_missed_right_after_a_change_of_line() {
    let place = place().await;
    let worker = place.worker().await;
    let mut names = Vec::new();
    for moment in (44..80).step_by(2) {
        commit(&worker.folder, &format!("{moment}")).await;
        git(&worker.folder, &["branch", "-m", &format!("before/{moment:03}")]).await;
        sleep(Duration::from_millis(moment)).await;
        names.push(format!("in-{moment:03}/line"));
        git(&worker.folder, &["branch", "-m", names.last().unwrap()]).await;
        push(&worker.folder, names.last().unwrap()).await;
        place.until_published(&worker, &names.iter().map(String::as_str).collect::<Vec<_>>()).await;
    }
}

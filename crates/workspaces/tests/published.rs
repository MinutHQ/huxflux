use crate::support::{create, hub, on_line, repository};
use huxflux_kernel::WorkspaceId;
use huxflux_protocol::{
    Published, WORKSPACE_BROWSER, WORKSPACE_LINE, WORKSPACE_PROCESSES, WORKSPACE_PUBLISHED, WorkspaceBrowser,
    WorkspaceLine, WorkspaceProcesses, WorkspacePublished,
};
use huxflux_store::Replay;
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{Work, work_in};

const AT: &str = "https://example.com/app.git";

struct Place {
    hub: Hub,
    runner: Runner,
    id: WorkspaceId,
}

impl Place {
    async fn new() -> Self {
        let hub = hub();
        let machine = hub.pair().await;
        let new = on_line(repository(&hub).await, "a");
        let id = create(&hub, machine, new).await.unwrap();
        let runner = hub.connect(machine).await;
        Self { hub, runner, id }
    }

    async fn line(&mut self, line: Option<&str>) {
        let line = WorkspaceLine { workspace: self.id, line: line.map(Into::into), operation: None };
        self.runner.say(WORKSPACE_LINE, &line).await;
    }

    async fn publish(&mut self, other_lines: &[&str], published: &[(&str, &[&str])]) {
        let published = published.iter().map(|(line, commits)| Published {
            address: AT.into(),
            line: Some((*line).into()),
            commits: commits.iter().map(ToString::to_string).collect(),
        });
        let content = WorkspacePublished {
            workspace: self.id,
            other_lines: other_lines.iter().map(ToString::to_string).collect(),
            published: published.collect(),
        };
        self.runner.say(WORKSPACE_PUBLISHED, &content).await;
    }

    async fn work(&self) -> Work {
        let id = self.id;
        self.hub.read(move |connection| work_in(connection, id)).await
    }

    async fn told(&self) -> usize {
        let events = self.hub.events_about(&format!("workspace:{}", self.id)).await;
        events.iter().filter(|kind| *kind == "workspace.published").count()
    }
}

fn commits(work: &Work) -> Vec<(&str, Vec<&str>)> {
    work.published
        .iter()
        .map(|one| (one.line.as_deref().unwrap(), one.commits.iter().map(String::as_str).collect()))
        .collect()
}

#[tokio::test]
async fn every_line_is_kept() {
    let mut place = Place::new().await;
    for line in [Some("a"), Some("b"), None, Some("a"), Some("c")] {
        place.line(line).await;
    }
    place.publish(&["beside", "a"], &[]).await;
    place.publish(&[], &[]).await;
    assert_eq!(place.work().await.lines, ["a", "b", "c", "beside"]);
}

#[tokio::test]
async fn what_was_published_is_kept_when_the_machine_forgets_it() {
    let mut place = Place::new().await;
    place.publish(&[], &[("a", &["1"])]).await;
    place.publish(&[], &[("a", &["3", "2", "1"]), ("b", &["3"])]).await;
    place.publish(&[], &[("c", &["4"])]).await;
    let work = place.work().await;
    assert_eq!(commits(&work), [("a", vec!["1", "2", "3"]), ("b", vec!["3"]), ("c", vec!["4"])]);
    assert!(work.published[0].first_at_ms <= work.published[0].last_at_ms);
}

#[tokio::test]
async fn only_something_new_is_an_event() {
    let mut place = Place::new().await;
    place.publish(&[], &[("a", &["1"])]).await;
    assert_eq!(place.told().await, 1);
    place.publish(&[], &[("a", &["1"])]).await;
    place.publish(&[], &[]).await;
    assert_eq!(place.told().await, 1);
    place.publish(&[], &[("b", &["1"])]).await;
    assert_eq!(place.told().await, 2);
}

#[tokio::test]
async fn another_machine_cannot_report_about_it() {
    let mut place = Place::new().await;
    let other = place.hub.pair().await;
    let own = std::mem::replace(&mut place.runner, place.hub.connect(other).await);
    place.publish(&["b"], &[("a", &["1"])]).await;
    assert_eq!(place.work().await, Work::default());
    place.runner = own;
    place.publish(&["b"], &[("a", &["1"])]).await;
    assert_eq!(place.work().await.lines, ["b"]);
}

#[tokio::test]
async fn clients_hear_when_a_browser_opens_and_closes() {
    let mut place = Place::new().await;
    let topic = format!("workspace:{}", place.id);
    let before = place.hub.events_about(&topic).await.len();
    for is_open in [true, false] {
        let content = WorkspaceBrowser { workspace: place.id, is_open };
        place.runner.say(WORKSPACE_BROWSER, &content).await;
    }
    let events = place.hub.events_about(&topic).await;
    assert_eq!(events[before..], ["workspace.browser_opened", "workspace.browser_closed"]);

    let other = place.hub.pair().await;
    let mut stranger = place.hub.connect(other).await;
    stranger.say(WORKSPACE_BROWSER, &WorkspaceBrowser { workspace: place.id, is_open: true }).await;
    assert_eq!(place.hub.events_about(&topic).await.len(), events.len());
}

#[tokio::test]
async fn clients_hear_when_processes_change_but_only_from_their_own_machine() {
    let mut place = Place::new().await;
    let topic = format!("workspace:{}", place.id);
    let before = place.hub.events_about(&topic).await.len();
    let content = WorkspaceProcesses { workspace: place.id, running: 1, ports: Vec::new(), left_running: 1 };
    place.runner.say(WORKSPACE_PROCESSES, &content).await;
    let other = place.hub.pair().await;
    place.hub.connect(other).await.say(WORKSPACE_PROCESSES, &content).await;
    assert_eq!(place.hub.events_about(&topic).await[before..], ["workspace.processes_changed"]);
    let Replay::Events(all) = place.hub.store.events_after(0, 10_000).await.unwrap() else { panic!() };
    let told = &all.iter().rfind(|event| event.kind == "workspace.processes_changed").unwrap().data;
    assert_eq!((&told["running"], &told["left_running"]), (&1.into(), &1.into()));
}

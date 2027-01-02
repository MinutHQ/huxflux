//! The user opens a pull request for work that was pushed.

use crate::support::{MINUTE, Worker, World};
use huxflux_kernel::{PullId, WorkspaceId};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{WORKSPACE_LINE, WorkspaceLine};
use huxflux_pulls::{HostErrorKind, OpenPull, open_pull};

async fn on_line(world: &mut World, worker: Worker, line: &str) {
    let content = WorkspaceLine { workspace: worker.workspace, line: Some(line.into()), operation: None };
    world.runner.say(WORKSPACE_LINE, &content).await;
}

fn new(workspace: WorkspaceId) -> OpenPull {
    OpenPull { workspace, title: " Add it ".into(), text: "Why".into(), base: None, draft: false }
}

async fn open(world: &World, new: OpenPull) -> Result<PullId, &'static str> {
    open_pull(&world.hub.store, &world.hosts(), Caller::User, new).await.map_err(|error| error.code())
}

#[tokio::test]
async fn it_belongs_to_the_agent_at_once_and_is_opened_only_once() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    on_line(&mut world, worker, "a").await;
    assert_eq!(open(&world, new(worker.workspace)).await, Err("not_pushed"));
    world.publish(worker, "a", "c").await;
    let id = open(&world, new(worker.workspace)).await.unwrap();
    assert_eq!(world.host.requests(), ["repository me/app", "open me/app me/app:a main Add it"]);
    assert_eq!(world.numbers(worker).await, [1]);
    assert_eq!(world.pull(1).await.summary.unwrap().title, "Add it", "before the queue has asked");
    world.pass(MINUTE).await;
    assert_eq!(open(&world, new(worker.workspace)).await, Ok(id));
    assert_eq!((world.numbers(worker).await, world.host.details_of_now().len()), (vec![1], 1));
}

#[tokio::test]
async fn work_from_a_fork_goes_to_where_the_fork_came_from() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.fork("them/app", "me/fork");
    on_line(&mut world, worker, "main").await;
    world.publish_to(worker, "me/fork", Some("main"), "c").await;
    open(&world, OpenPull { base: Some("next".into()), ..new(worker.workspace) }).await.unwrap();
    assert_eq!(world.found(worker).await, [("them/app".into(), 1)]);
    let requests = world.host.requests();
    assert_eq!(requests.last().unwrap(), "open them/app me/fork:main next Add it");
}

#[tokio::test]
async fn it_says_what_is_missing() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    let id = worker.workspace;
    on_line(&mut world, worker, "b").await;
    world.publish(worker, "a", "c").await;
    assert_eq!(open(&world, new(id)).await, Err("not_pushed"), "that was another line");
    on_line(&mut world, worker, "main").await;
    world.publish(worker, "main", "c").await;
    assert_eq!(open(&world, new(id)).await, Err("same_line"));
    assert_eq!(open(&world, OpenPull { title: " ".into(), ..new(id) }).await, Err("invalid_pull"));
    assert_eq!(open(&world, new(WorkspaceId::generate())).await, Err("workspace_not_found"));
    on_line(&mut world, worker, "c").await;
    world.publish_at(worker, "/home/me/other.git", Some("c"), "c").await;
    assert_eq!(open(&world, new(id)).await, Err("unknown_code_host"));

    let agent = Caller::Agent(Subject { agent: worker.agent, project: None });
    let refused = open_pull(&world.hub.store, &world.hosts(), agent, new(id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    assert_eq!(world.numbers(worker).await, Vec::<u64>::new());
}

#[tokio::test]
async fn a_host_that_asked_to_wait_is_left_alone() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    on_line(&mut world, worker, "a").await;
    world.publish(worker, "a", "c").await;
    world.host.fail(&[HostErrorKind::RateLimited { until_ms: Some(world.now_ms() + 60_000) }]);
    world.settle().await;
    world.host.requests();
    assert_eq!(open(&world, new(worker.workspace)).await, Err("rate_limited"));
    assert_eq!(world.host.requests(), Vec::<String>::new());
    world.clock.advance(MINUTE);
    world.host.fail(&[HostErrorKind::NotSignedIn]);
    assert_eq!(open(&world, new(worker.workspace)).await, Err("not_signed_in"));
}

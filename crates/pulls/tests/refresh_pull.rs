use std::time::Duration;

use crate::support::{MINUTE, World, open};
use huxflux_kernel::PullId;
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{HostErrorKind, refresh_pull};

async fn refresh(world: &World, caller: Caller, id: PullId) -> Result<(), &'static str> {
    world.hub.write(move |tx| refresh_pull(tx, caller, id)).await.map_err(|error| error.code())
}

#[tokio::test]
async fn it_is_read_at_once_unless_that_was_just_done() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(10 * MINUTE).await;
    let id = world.id(1).await;
    let agent = Caller::Agent(Subject { agent: worker.agent, project: None });
    assert_eq!(refresh(&world, agent, id).await, Err("user_only"));
    assert_eq!(refresh(&world, Caller::User, PullId::generate()).await, Err("pull_not_found"));

    world.clock.advance(Duration::from_secs(10));
    world.host.requests();
    for _ in 0..3 {
        assert_eq!(refresh(&world, Caller::User, id).await, Ok(()));
    }
    world.settle().await;
    refresh(&world, Caller::User, id).await.unwrap();
    world.settle().await;
    assert_eq!(world.host.requests(), ["details me/app [1]"]);
    let events = world.hub.events_about(&format!("pull:{id}")).await;
    assert_eq!(events.last().unwrap(), "pull.read", "apps hear that it is still the same");
}

#[tokio::test]
async fn a_failure_is_shown_and_does_not_block_the_queue() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(10 * MINUTE).await;
    let id = world.id(1).await;
    world.host.break_repository("me/app", Some(HostErrorKind::NotAllowed));
    refresh(&world, Caller::User, id).await.unwrap();
    world.settle().await;
    let pull = world.pull(1).await;
    assert_eq!(pull.problem.unwrap().code, "not_allowed");
    assert!(pull.summary.is_some(), "what was known stays");
    world.host.requests();
    world.pass(30 * MINUTE).await;
    assert_eq!(world.host.requests(), [""; 0]);

    world.host.break_repository("me/app", None);
    refresh(&world, Caller::User, id).await.unwrap();
    world.settle().await;
    assert_eq!(world.pull(1).await.problem, None);
}

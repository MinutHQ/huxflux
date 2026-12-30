use crate::support::{MINUTE, World, open};
use huxflux_kernel::PullId;
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{CheckState, unlink_pull};

#[tokio::test]
async fn it_is_not_found_again_and_nothing_more_is_told() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.settle().await;
    let id = world.id(1).await;
    let agent = Caller::Agent(Subject { agent: worker.agent, project: None });
    let denied = world.hub.write(move |tx| unlink_pull(tx, agent, id, worker.agent)).await;
    assert_eq!(denied.unwrap_err().code(), "user_only");
    for _ in 0..2 {
        world.hub.write(move |tx| unlink_pull(tx, Caller::User, id, worker.agent)).await.unwrap();
    }
    world.publish(worker, "a", "2").await;
    world.host.update(1, |details| details.summary.commit = "2".into());
    world.host.check(1, "test", CheckState::Failed);
    world.pass(30 * MINUTE).await;
    assert_eq!(world.numbers(worker).await, [0; 0]);
    world.assert_not_told().await;
    let events = world.hub.events_about(&format!("pull:{id}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "pull.unlinked").count(), 1);
}

#[tokio::test]
async fn an_unknown_one_is_an_error() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    let id = PullId::generate();
    let result = world.hub.write(move |tx| unlink_pull(tx, Caller::User, id, worker.agent)).await;
    assert_eq!(result.unwrap_err().code(), "pull_not_found");
}

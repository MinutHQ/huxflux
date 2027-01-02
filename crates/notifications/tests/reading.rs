//! What the user has read on one device doesn't stay on another.

use crate::support::{MOMENT, User, World};
use huxflux_agents::{dismiss_failure, mark_read, mark_unread};
use huxflux_attention::needs;
use huxflux_kernel::{AgentId, ProjectId};
use huxflux_protocol::{Failure, Outcome, TURN_ENDED, TurnEnded};
use huxflux_tools::{Role, set_role};

async fn open(world: &World, id: AgentId) {
    world.run(move |tx| mark_read(tx, User, id, u64::MAX)).await;
}

async fn fail(world: &mut World, id: AgentId) -> huxflux_kernel::TurnId {
    let turn = world.start(id).await;
    let outcome = Outcome::Failed(Failure { code: "x".into(), message: "No memory".into() });
    world.runner.say(TURN_ENDED, &TurnEnded { turn, outcome }).await;
    turn
}

#[tokio::test]
async fn reading_a_chat_takes_its_notifications_back_everywhere() {
    let mut world = World::new().await;
    world.phone("one").await;
    world.phone("two").await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let turn = world.start(ann).await;
    world.ask(turn, "Which?").await;
    world.pass(MOMENT).await;
    let done = world.start(bob).await;
    world.finish(done).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.shown().len(), 4);

    open(&world, ann).await;
    world.settle().await;
    assert_eq!(world.phones.shown(), ["bob: It has finished."; 2]);
    assert_eq!(world.hub.read(needs).await.len(), 1, "it still waits for an answer");
    open(&world, bob).await;
    world.settle().await;
    assert_eq!(world.phones.shown().len(), 0);

    for phone in ["one", "two"] {
        world.phones.heard(phone);
    }
    for id in [ann, bob] {
        world.run(move |tx| mark_unread(tx, User, id)).await;
    }
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one").len(), 0, "a reminder in the list is no news");
    world.ask(turn, "And where?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["ann: And where?"]);
}

#[tokio::test]
async fn what_was_read_before_it_was_sent_is_never_sent() {
    let mut world = World::new().await;
    world.phone("one").await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    world.asks(ann, "Which?").await;
    fail(&mut world, bob).await;
    world.pass(MOMENT / 2).await;
    open(&world, ann).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["bob: No memory"], "only the chat that was read");

    let turn = world.start(bob).await;
    world.finish(turn).await;
    open(&world, bob).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["(taken back)"], "it was read before the hub looked");
}

#[tokio::test]
async fn a_dismissed_failure_goes_from_every_device_and_the_next_one_comes() {
    let mut world = World::new().await;
    world.phone("one").await;
    let ann = world.worker("ann").await;
    let turn = fail(&mut world, ann).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.shown(), ["ann: No memory"]);
    world.run(move |tx| dismiss_failure(tx, User, turn)).await;
    world.settle().await;
    assert_eq!(world.phones.shown().len(), 0);
    world.phones.heard("one");
    fail(&mut world, ann).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["ann: No memory"]);
}

#[tokio::test]
async fn a_question_of_a_worker_in_a_project_is_announced_although_its_chat_is_never_unread() {
    let mut world = World::new().await;
    world.phone("one").await;
    let (ann, project) = (world.worker("ann").await, Some(ProjectId::generate()));
    world.run(move |tx| set_role(tx, ann, Role::Worker, project)).await;
    world.asks(ann, "Which?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["ann: Which?"]);
}

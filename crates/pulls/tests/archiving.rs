//! When a chat whose work is merged is archived by itself.

use huxflux_agents::{Archiving, is_active, set_archiving};
use huxflux_policy::Caller;
use huxflux_pulls::{PullAddress, PullState, link_pull};

use crate::{
    merge::{merge, order},
    support::{MINUTE, Worker, World, open},
};

/// A chat that works nowhere else, with one open pull request.
async fn with_pull() -> (World, Worker) {
    let mut world = World::new().await;
    let settings = Archiving { archive_merged: true, stop_programs: false };
    world.hub.write(move |tx| set_archiving(tx, Caller::User, settings)).await.unwrap();
    let worker = world.worker().await;
    world.publish(worker, "a", "c1").await;
    world.host.put(open(1, "a", "c1", &world.clock));
    world.pass(MINUTE).await;
    (world, worker)
}

async fn is_there(world: &World, worker: Worker) -> bool {
    world.hub.read(move |connection| is_active(connection, worker.agent)).await
}

#[tokio::test]
async fn a_merge_at_the_host_counts_and_a_closed_one_does_not() {
    for (state, stays) in [(PullState::Merged, false), (PullState::Closed, true)] {
        let (world, worker) = with_pull().await;
        world.host.close(1, state);
        world.pass(30 * MINUTE).await;
        assert_eq!(world.pull(1).await.summary.unwrap().state, state);
        assert_eq!(is_there(&world, worker).await, stays);
    }
}

#[tokio::test]
async fn a_merge_from_here_counts_at_once() {
    let (world, worker) = with_pull().await;
    merge(&world, world.id(1).await, order("c1")).await.unwrap();
    assert!(!is_there(&world, worker).await);
}

#[tokio::test]
async fn it_stays_while_another_one_is_open() {
    let (mut world, worker) = with_pull().await;
    world.publish(worker, "b", "c2").await;
    // The hub hears of both at the same time.
    world.host.close(1, PullState::Merged);
    world.host.put(open(2, "b", "c2", &world.clock));
    world.pass(30 * MINUTE).await;
    assert_eq!(world.numbers(worker).await.len(), 2);
    assert!(is_there(&world, worker).await);
    world.host.close(2, PullState::Merged);
    world.pass(30 * MINUTE).await;
    assert!(!is_there(&world, worker).await);
}

#[tokio::test]
async fn linking_an_old_one_archives_nothing() {
    let (mut world, first) = with_pull().await;
    world.host.close(1, PullState::Merged);
    world.pass(30 * MINUTE).await;
    let other = world.worker().await;
    world.host.put(open(7, "old", "c7", &world.clock));
    world.host.close(7, PullState::Merged);
    world.pass(30 * MINUTE).await;
    let known = world.pull(1).await;
    let address = PullAddress { host: known.host, repository: known.repository, number: 7 };
    world.hub.write(move |tx| link_pull(tx, Caller::User, other.agent, address)).await.unwrap();
    world.pass(30 * MINUTE).await;
    assert_eq!(world.pull(7).await.summary.unwrap().state, PullState::Merged);
    assert!(is_there(&world, other).await && !is_there(&world, first).await);
}

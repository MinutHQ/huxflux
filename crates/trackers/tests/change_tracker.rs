use std::collections::BTreeMap;

use crate::support::{Fault, MINUTE, User, World, key, labelled};
use huxflux_kernel::TrackerId;
use huxflux_tasks::{Progress, finish_task};
use huxflux_trackers::{Sends, TrackerChange, TrackerErrorKind, change_tracker};

async fn change(world: &World, new: TrackerChange) -> Result<(), &'static str> {
    let id = world.id;
    world.run(move |tx| change_tracker(tx, User, id, new)).await
}

#[tokio::test]
async fn another_key_is_tried_at_once() {
    let world = World::new().await;
    world.own.fail(&[Fault::Error(TrackerErrorKind::NotSignedIn)]);
    world.settle().await;
    assert_eq!(world.connection().await.problem.unwrap().code, "not_signed_in");
    world.own.asked();
    change(&world, TrackerChange { key: Some(key("another")), ..TrackerChange::default() }).await.unwrap();
    world.settle().await;
    assert_eq!(world.own.asked(), ["person"]);
    assert_eq!(world.connection().await.problem, None);
}

#[tokio::test]
async fn another_filter_finds_old_issues_too() {
    let world = World::with(vec![labelled("nothing")], Sends::default()).await;
    world.pass(20 * MINUTE).await;
    assert_eq!(world.titles().await, [""; 0]);
    world.own.asked();
    let filters = Some(vec![labelled("agent")]);
    change(&world, TrackerChange { filters, ..TrackerChange::default() }).await.unwrap();
    world.settle().await;
    assert_eq!(world.own.asked()[0], "matching all 0");
    assert_eq!(world.titles().await.len(), 3);
}

#[tokio::test]
async fn what_is_switched_on_counts_from_then_on() {
    let off = Sends { state: false, result: false, comments: false, agent_comments: false };
    let world = World::with(Vec::new(), off).await;
    let id = world.linked("WEB-1").await;
    world.write(id, User, "Before").await;
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.settle().await;
    assert_eq!((world.own.progress("id-1"), world.own.said().len()), (Progress::Open, 0));
    let sends = Some(Sends::default());
    change(&world, TrackerChange { sends, ..TrackerChange::default() }).await.unwrap();
    world.write(id, User, "After").await;
    world.settle().await;
    assert_eq!((world.own.progress("id-1"), world.own.said()), (Progress::Open, vec!["me: After".into()]));
}

#[tokio::test]
async fn another_meaning_of_a_state_moves_nothing() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    let states = Some(BTreeMap::from([(Progress::Done, "Todo".to_owned())]));
    change(&world, TrackerChange { states, ..TrackerChange::default() }).await.unwrap();
    world.pass(20 * MINUTE).await;
    assert_eq!(world.task(id).await.task.state, huxflux_tasks::TaskState::Ready);
    assert_eq!(world.own.progress("id-1"), Progress::Open);
}

#[tokio::test]
async fn one_that_is_not_connected_can_not_be_changed() {
    let world = World::new().await;
    let id = TrackerId::generate();
    let changed = world.run(move |tx| change_tracker(tx, User, id, TrackerChange::default())).await;
    assert_eq!(changed, Err("tracker_not_found"));
}

/// Changes the connection while a request is on its way.
async fn change_meanwhile(world: &World, new: TrackerChange) {
    world.own.held.store(true, std::sync::atomic::Ordering::SeqCst);
    let (queue, id) = (world.queue.clone(), world.id);
    let asking = tokio::spawn(async move { queue.step(id).await.unwrap() });
    world.own.arrived.notified().await;
    change(world, new).await.unwrap();
    world.own.released.notify_one();
    asking.await.unwrap();
}

#[tokio::test]
async fn an_answer_to_the_old_key_says_nothing_about_the_new_one() {
    let world = World::new().await;
    world.own.fail(&[Fault::Error(TrackerErrorKind::NotSignedIn)]);
    change_meanwhile(&world, TrackerChange { key: Some(key("another")), ..TrackerChange::default() }).await;
    let connection = world.connection().await;
    assert_eq!((connection.problem, connection.waits_until_ms), (None, None));
}

#[tokio::test]
async fn an_answer_to_the_old_filters_brings_nothing_in() {
    let world = World::with(vec![labelled("nothing")], Sends::default()).await;
    world.queue.step(world.id).await.unwrap();
    let filters = Some(vec![labelled("agent")]);
    change_meanwhile(&world, TrackerChange { filters, ..TrackerChange::default() }).await;
    world.own.asked();
    world.settle().await;
    assert_eq!(world.own.asked()[0], "matching all 0", "old issues are looked for too");
}

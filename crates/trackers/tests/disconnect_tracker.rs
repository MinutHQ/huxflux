use std::sync::Arc;

use crate::support::{MINUTE, User, World};
use huxflux_kernel::TrackerId;
use huxflux_trackers::{Step, disconnect_tracker};

#[tokio::test]
async fn its_tasks_stay_and_nothing_is_asked_any_more() {
    let world = World::new().await;
    let task = world.linked("WEB-1").await;
    let id = world.id;
    world.run(move |tx| disconnect_tracker(tx, User, id)).await.unwrap();
    assert_eq!(world.queue.step(id).await.unwrap(), Step::WaitUntil(None));
    assert_eq!(world.own.asked(), [""; 0]);
    let task = world.task(task).await.task;
    assert_eq!((task.title.as_str(), task.issue.unwrap().is_linked), ("Issue 1", false));
    let kinds = world.hub.events_about(&format!("tracker:{id}")).await;
    assert_eq!(kinds.last().map(String::as_str), Some("tracker.removed"));
    let other = TrackerId::generate();
    let refused = world.run(move |tx| disconnect_tracker(tx, User, other)).await;
    assert_eq!(refused, Err("tracker_not_found"));
}

#[tokio::test]
async fn an_answer_that_comes_afterwards_changes_nothing() {
    let world = World::new().await;
    let task = world.linked("WEB-1").await;
    world.own.change("id-1", |issue| issue.title = "Late".into());
    world.clock.advance(MINUTE);
    world.own.held.store(true, std::sync::atomic::Ordering::SeqCst);
    let (queue, id, own) = (world.queue.clone(), world.id, Arc::clone(&world.own));
    let asking = tokio::spawn(async move { queue.step(id).await.unwrap() });
    own.arrived.notified().await;
    world.run(move |tx| disconnect_tracker(tx, User, id)).await.unwrap();
    own.released.notify_one();
    asking.await.unwrap();
    assert_eq!(world.task(task).await.task.title, "Issue 1");
}

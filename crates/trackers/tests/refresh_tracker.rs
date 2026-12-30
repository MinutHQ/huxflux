use crate::support::{Fault, User, World};
use huxflux_trackers::{TrackerErrorKind, refresh_tracker};

#[tokio::test]
async fn the_user_does_not_have_to_wait() {
    let world = World::new().await;
    let task = world.linked("WEB-1").await;
    world.own.change("id-1", |issue| issue.title = "New".into());
    world.settle().await;
    assert_eq!(world.task(task).await.task.title, "Issue 1");
    let id = world.id;
    world.run(move |tx| refresh_tracker(tx, User, id)).await.unwrap();
    world.settle().await;
    assert_eq!(world.task(task).await.task.title, "New");
}

#[tokio::test]
async fn a_reached_limit_counts_for_the_user_too() {
    let world = World::new().await;
    world.linked("WEB-1").await;
    let until_ms = world.now_ms() + 3_600_000;
    let id = world.id;
    for (fault, expected) in
        [(TrackerErrorKind::Unavailable, 1), (TrackerErrorKind::RateLimited { until_ms: Some(until_ms) }, 0)]
    {
        world.own.fail(&[Fault::Error(fault)]);
        world.run(move |tx| refresh_tracker(tx, User, id)).await.unwrap();
        world.settle().await;
        world.own.asked();
        world.run(move |tx| refresh_tracker(tx, User, id)).await.unwrap();
        world.settle().await;
        assert_eq!(world.own.asked().len(), expected, "{fault:?}");
    }
    assert_eq!(world.connection().await.waits_until_ms, Some(until_ms));
}

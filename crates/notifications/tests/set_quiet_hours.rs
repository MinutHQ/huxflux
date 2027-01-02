use std::time::Duration;

use crate::support::{MOMENT, User, World};
use huxflux_notifications::{QuietHours, set_quiet_hours};

fn hours(from: &str, to: &str) -> QuietHours {
    QuietHours { from: from.parse().unwrap(), to: to.parse().unwrap(), zone: "UTC".into() }
}

/// It is noon.
#[tokio::test]
async fn what_still_waits_after_quiet_hours_is_one_notification() {
    let mut world = World::new().await;
    world.phone("one").await;
    let workers = [world.worker("ann").await, world.worker("bob").await, world.worker("cid").await];
    let quiet = hours("11:00", "13:00");
    world.run(move |tx| set_quiet_hours(tx, User, Some(&quiet))).await;
    let mut questions = Vec::new();
    for worker in workers {
        questions.push(world.asks(worker, "Which?").await);
        world.pass(Duration::from_mins(10)).await;
    }
    world.answer(questions[1]).await;
    assert_eq!(world.phones.heard("one").len(), 0);
    world.pass(Duration::from_mins(29)).await;
    assert_eq!(world.phones.heard("one").len(), 0);
    world.pass(Duration::from_mins(2)).await;
    assert_eq!(world.phones.heard("one"), ["2 things need you: ann, cid"]);
}

#[tokio::test]
async fn when_quiet_hours_are_switched_off_what_waits_is_sent() {
    let mut world = World::new().await;
    world.phone("one").await;
    let quiet = hours("11:00", "13:00");
    world.run(move |tx| set_quiet_hours(tx, User, Some(&quiet))).await;
    let ann = world.worker("ann").await;
    let question = world.asks(ann, "Which?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one").len(), 0);
    world.run(|tx| set_quiet_hours(tx, User, None)).await;
    world.settle().await;
    assert_eq!(world.phones.heard("one"), ["ann: Which?"]);

    let quiet = hours("11:00", "13:00");
    world.run(move |tx| set_quiet_hours(tx, User, Some(&quiet))).await;
    world.answer(question).await;
    world.settle().await;
    assert_eq!(world.phones.heard("one"), ["(taken back)"], "taking back makes no noise");
}

#[tokio::test]
async fn wrong_hours_are_refused() {
    let world = World::new().await;
    let wrong = hours("11:00", "11:00");
    let result = world.hub.write(move |tx| set_quiet_hours(tx, User, Some(&wrong))).await;
    assert_eq!(result.unwrap_err().code(), "invalid_hours");
}

//! Limits, failures and the number of requests.

use crate::support::{Fault, MINUTE, World, labelled, named};
use huxflux_kernel::Used;
use huxflux_tasks::Progress;
use huxflux_trackers::{Sends, TrackerErrorKind};

#[tokio::test]
async fn quiet_hours_cost_little() {
    let world = World::with(vec![labelled("agent")], Sends::default()).await;
    let id = world.add(named("WEB-1")).await.unwrap();
    world.settle().await;
    world.start(id).await;
    world.pass(10 * MINUTE).await;
    world.own.asked();
    world.pass(6 * 60 * MINUTE).await;
    let asked = world.own.asked();
    let count = |kind: &str| asked.iter().filter(|asked| asked.starts_with(kind)).count();
    // One worker is busy, so its issue is read every other minute, and the others along with it.
    assert!((178..=185).contains(&count("issues ")), "{}", count("issues "));
    assert!((71..=144).contains(&count("matching ")), "{}", count("matching "));
    assert_eq!(asked.len(), count("issues ") + count("matching "), "nothing else");
}

#[tokio::test]
async fn a_finished_issue_is_left_alone_after_a_week() {
    let world = World::new().await;
    world.linked("WEB-1").await;
    world.own.move_to("id-1", Progress::Done);
    world.pass(2 * MINUTE).await;
    world.clock.advance(6 * 24 * 60 * MINUTE);
    assert!(world.settle().await.is_some());
    world.pass(25 * 60 * MINUTE).await;
    assert_eq!(world.settle().await, None);
}

#[tokio::test]
async fn the_background_keeps_to_its_share_of_the_limit() {
    let world = World::with(vec![labelled("agent")], Sends::default()).await;
    let hour = 60 * MINUTE;
    let resets_at_ms = world.now_ms() + i64::try_from(hour.as_millis()).unwrap();
    world.own.limit(Used { cost: 1, size: 50, remaining: 50, resets_at_ms });
    let id = world.add(named("WEB-1")).await.unwrap();
    world.settle().await;
    world.start(id).await;
    world.pass(59 * MINUTE).await;
    let asked = world.own.asked();
    let own = asked.iter().filter(|asked| asked.starts_with("issues id") || asked.starts_with("matching"));
    assert!(own.count() <= 10, "{asked:?}");
    // What the user does isn't held back.
    world.write(id, crate::support::User, "Now").await;
    world.settle().await;
    assert_eq!(world.own.said(), ["me: Now"]);
}

#[tokio::test]
async fn a_reached_limit_is_respected_to_the_end() {
    let world = World::new().await;
    world.linked("WEB-1").await;
    let until_ms = world.now_ms() + 40 * 60_000;
    world.own.fail(&[Fault::Error(TrackerErrorKind::RateLimited { until_ms: Some(until_ms) })]);
    world.pass(35 * MINUTE).await;
    assert_eq!(world.own.asked().len(), 1);
    let connection = world.connection().await;
    assert_eq!(connection.problem.unwrap().code, "rate_limited");
    world.pass(6 * MINUTE).await;
    assert_eq!(world.own.asked(), ["issues id-1"]);
    assert_eq!(world.connection().await.problem, None);
}

#[tokio::test]
async fn a_tracker_that_is_down_is_asked_less_and_less() {
    let world = World::new().await;
    world.linked("WEB-1").await;
    world.own.fail(&vec![Fault::Error(TrackerErrorKind::Unavailable); 100]);
    world.pass(60 * MINUTE).await;
    let count = world.own.asked().len();
    assert!((8..=15).contains(&count), "{count}");
}

#[tokio::test]
async fn an_issue_that_could_not_be_read_this_time_is_not_gone() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.own.fail(&[Fault::Failed("id-1".into())]);
    world.pass(MINUTE).await;
    assert!(!world.task(id).await.task.issue.unwrap().is_gone);
}

#[tokio::test]
async fn many_issues_all_get_their_turn() {
    let world = World::with(vec![labelled("agent")], Sends::default()).await;
    (4..=60).for_each(|number| world.own.add(number));
    world.pass(11 * MINUTE).await;
    world.own.asked();
    world.pass(6 * MINUTE).await;
    let asked = world.own.asked().join(" ");
    let read = (1..=60).filter(|number| asked.split(' ').any(|word| word == format!("id-{number}")));
    assert_eq!(read.count(), 60);
}

#[tokio::test]
async fn looking_for_new_issues_keeps_to_the_share_too() {
    let world = World::with(vec![labelled("nothing")], Sends::default()).await;
    let resets_at_ms = world.now_ms() + 60 * 60_000;
    world.own.limit(Used { cost: 1, size: 30, remaining: 30, resets_at_ms });
    world.pass(59 * MINUTE).await;
    let searched = world.own.asked().iter().filter(|asked| asked.starts_with("matching")).count();
    assert!((4..=6).contains(&searched), "{searched}");
}

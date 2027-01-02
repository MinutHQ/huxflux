//! How often a code host is asked, and what happens when it doesn't answer.

use std::{sync::Arc, time::Duration};

use crate::support::{Host, MINUTE, World, comment, open};
use huxflux_policy::Caller;
use huxflux_pulls::{CheckState, HostErrorKind, PullState, Queue, refresh_pull};

const HOUR: Duration = Duration::from_hours(1);

#[tokio::test]
async fn many_workers_in_one_repository_need_one_request() {
    let mut world = World::new().await;
    for number in 0..10 {
        let worker = world.worker().await;
        world.publish(worker, &format!("line-{number}"), &format!("{number}")).await;
        world.host.put(open(number, &format!("line-{number}"), &format!("{number}"), &world.clock));
    }
    world.settle().await;
    let details = "details me/app [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]";
    assert_eq!(world.host.requests(), ["repository me/app", "changes me/app", details]);
}

#[tokio::test]
async fn nothing_is_asked_once_everything_is_merged() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(10 * MINUTE).await;
    let last = comment("c1", "ann", &world.clock);
    world.host.update(1, |details| details.comments.push(last));
    world.host.close(1, PullState::Merged);
    world.pass(20 * MINUTE).await;
    let other = world.worker().await;
    world.publish(other, "b", "2").await;
    world.host.put(open(2, "b", "2", &world.clock));
    world.pass(20 * MINUTE).await;
    let id = world.id(1).await;
    let pull = world.hub.read(move |connection| huxflux_pulls::pull(connection, id)).await;
    assert_eq!(pull.comments.len(), 1, "the user can still read what was said");
    world.host.close(2, PullState::Merged);
    world.pass(20 * MINUTE).await;
    assert_eq!(world.pull(1).await.summary.unwrap().state, PullState::Merged);
    world.host.requests();
    assert_eq!(world.settle().await, None);
    world.pass(HOUR).await;
    assert_eq!(world.host.requests(), [""; 0]);
}

#[tokio::test]
async fn running_checks_are_read_until_they_end() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.host.check(1, "test", CheckState::Pending);
    world.pass(5 * MINUTE).await;
    world.host.requests();
    world.pass(5 * MINUTE).await;
    let details = |asked: &[String]| asked.iter().filter(|one| one.starts_with("details")).count();
    assert_eq!(details(&world.host.requests()), 10);
    world.host.check(1, "test", CheckState::Passed);
    world.pass(MINUTE).await;
    world.host.requests();
    world.pass(HOUR).await;
    let asked = world.host.requests();
    assert!(asked.len() < 30 && details(&asked) <= 4, "{asked:?}");
}

#[tokio::test]
async fn a_limit_stops_only_its_account_and_loses_nothing() {
    let mut world = World::new().await;
    let other = Arc::new(Host::at("other.example", world.clock.clone()));
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.settle().await;
    world.host.requests();

    let until_ms = world.now_ms() + 1_800_000;
    world.host.fail(&[HostErrorKind::RateLimited { until_ms: Some(until_ms) }]);
    world.host.update(1, |_| {});
    world.host.check(1, "test", CheckState::Failed);
    world.pass(MINUTE).await;
    assert_eq!(world.host.requests().len(), 1, "not asked again");
    let id = world.id(1).await;
    world.hub.write(move |tx| refresh_pull(tx, Caller::User, id)).await.unwrap();
    assert_eq!(world.settle().await, Some(until_ms), "not even for the user");
    world.assert_not_told().await;
    let queue = Queue::new(world.hub.store.clone(), other.clone());
    queue.step().await.unwrap();
    assert_eq!(world.settle().await, Some(until_ms), "another account changes nothing");

    world.pass(30 * MINUTE).await;
    assert!(world.told(worker).await.contains("Check \"test\" failed"));
    world.pass(HOUR).await;
    world.assert_not_told().await;
}

#[tokio::test]
async fn a_limit_without_a_time_is_waited_out_longer_each_time() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.fail(&[HostErrorKind::RateLimited { until_ms: None }; 3]);
    world.publish(worker, "a", "1").await;
    let mut waits = Vec::new();
    for _ in 0..3 {
        let until = world.settle().await.unwrap();
        waits.push((until - world.now_ms()) / 60_000);
        world.clock.advance(Duration::from_millis((until - world.now_ms()).try_into().unwrap()));
    }
    assert_eq!(waits, [1, 2, 4]);
}

#[tokio::test]
async fn one_broken_repository_does_not_stop_the_others() {
    let mut world = World::new().await;
    let (a, b) = (world.worker().await, world.worker().await);
    world.host.break_repository("me/app", Some(HostErrorKind::Unavailable));
    world.publish(a, "a", "1").await;
    world.publish_to(b, "me/site", Some("a"), "2").await;
    let mut site = open(1, "a", "2", &world.clock);
    site.summary.from = Some("me/site".into());
    world.host.put_in("me/site", site);
    world.pass(HOUR).await;
    assert_eq!(world.numbers(b).await, [1]);
    let asked = world.host.requests();
    let broken = asked.iter().filter(|one| one.ends_with("me/app")).count();
    assert!((5..20).contains(&broken), "{broken}");

    world.host.break_repository("me/app", None);
    world.host.put(open(2, "a", "1", &world.clock));
    world.pass(HOUR).await;
    assert_eq!(world.numbers(a).await, [2], "it recovers by itself");
}

#[tokio::test]
async fn what_is_not_allowed_is_shown_and_not_repeated() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.break_repository("me/app", Some(HostErrorKind::NotAllowed));
    world.publish(worker, "a", "1").await;
    world.pass(50 * MINUTE).await;
    assert_eq!(world.host.requests(), ["repository me/app"]);
    world.host.break_repository("me/app", None);
    world.host.put(open(1, "a", "1", &world.clock));
    world.publish(worker, "a", "2").await;
    world.settle().await;
    assert_eq!(world.numbers(worker).await, [1], "new work tries again");
}

#[tokio::test]
async fn the_background_leaves_most_of_the_limit_to_the_user() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    for number in 0..60 {
        let repository = format!("me/{number}");
        world.publish_to(worker, &repository, Some("a"), "1").await;
        let mut details = open(1, "a", "1", &world.clock);
        details.summary.from = Some(repository.clone());
        world.host.put_in(&repository, details);
    }
    world.pass(59 * MINUTE).await;
    let used = world.host.requests().len();
    assert!(world.host.used() <= 200, "{} of 1000", world.host.used());
    assert!(used >= 180, "{used}, although there was more to ask");
    assert_eq!(world.numbers(worker).await.len(), 60);

    let id = world.id(1).await;
    world.hub.write(move |tx| refresh_pull(tx, Caller::User, id)).await.unwrap();
    world.queue.step().await.unwrap();
    assert_eq!(world.host.requests().len(), 1, "the user doesn't wait");

    // Each request is saved to disk, so more hours take too long on a busy computer.
    world.pass(HOUR).await;
    let asked = world.host.requests();
    let is_asked = |number: i32| asked.contains(&format!("changes me/{number}"));
    assert!((0..60).all(is_asked), "everything gets its turn: {asked:?}");
}

#[tokio::test]
async fn little_is_asked_when_others_used_most_of_the_limit() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.use_up(995);
    world.publish(worker, "a", "1").await;
    world.pass(50 * MINUTE).await;
    assert!(world.host.requests().len() <= 3);
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(30 * MINUTE).await;
    assert_eq!(world.numbers(worker).await, [1]);
}

#[tokio::test]
async fn a_restart_repeats_and_skips_nothing() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(MINUTE).await;
    let first = comment("c1", "ann", &world.clock);
    world.host.update(1, |details| details.comments.push(first));
    world.pass(5 * MINUTE).await;
    assert!(world.told(worker).await.contains("about c1"));

    let second = comment("c2", "ann", &world.clock);
    world.host.update(1, |details| details.comments.push(second));
    world.queue = Queue::new(world.hub.store.clone(), world.host.clone());
    world.pass(10 * MINUTE).await;
    let text = world.told(worker).await;
    assert!(text.contains("about c2") && !text.contains("about c1"), "{text}");
    world.assert_not_told().await;
}

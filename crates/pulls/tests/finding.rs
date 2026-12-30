//! Which pull requests are found for which worker.

use std::time::Duration;

use crate::support::{MINUTE, World, open};
use huxflux_pulls::{PullState, Queue, Step};

#[tokio::test]
async fn work_split_into_three_and_a_stack_are_all_found() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    for (number, line) in [(1, "a"), (2, "b"), (3, "c"), (4, "b-on-top")] {
        world.publish(worker, line, &format!("commit-{line}")).await;
        world.host.put(open(number, line, &format!("commit-{line}"), &world.clock));
    }
    world.host.put(open(5, "others", "theirs", &world.clock));
    world.settle().await;
    assert_eq!(world.numbers(worker).await, [1, 2, 3, 4]);
    assert_eq!(world.hub.read(huxflux_pulls::pulls).await.len(), 4, "others aren't kept");
}

#[tokio::test]
async fn one_that_is_opened_later_is_found_too() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.pass(20 * MINUTE).await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(4 * MINUTE).await;
    assert_eq!(world.numbers(worker).await, [1]);
}

#[tokio::test]
async fn one_that_was_read_before_the_hub_heard_of_the_work_is_found() {
    let mut world = World::new().await;
    let (early, late) = (world.worker().await, world.worker().await);
    world.host.put(open(1, "late", "2", &world.clock));
    world.publish(early, "early", "1").await;
    world.pass(MINUTE).await;
    world.host.put(open(2, "newest", "3", &world.clock));
    world.pass(MINUTE).await;
    assert_eq!(world.numbers(late).await, [0; 0]);
    world.publish(late, "late", "2").await;
    world.settle().await;
    assert_eq!(world.numbers(late).await, [1]);
}

#[tokio::test]
async fn work_that_is_published_during_a_request_is_not_missed() {
    let mut world = World::new().await;
    let (first, second) = (world.worker().await, world.worker().await);
    world.publish(first, "a", "1").await;
    world.host.put(open(1, "b", "2", &world.clock));
    world.pass(MINUTE).await;
    world.host.put(open(2, "newest", "3", &world.clock));
    world.pass(MINUTE).await;
    let until_ms = world.settle().await.unwrap();
    world.clock.advance(Duration::from_millis((until_ms - world.now_ms()).try_into().unwrap()));

    let queue = Queue::new(world.hub.store.clone(), world.host.clone());
    world.host.hold();
    let asking = tokio::spawn(async move { queue.step().await.unwrap() });
    world.host.until_held().await;
    world.publish(second, "b", "2").await;
    world.host.release();
    asking.await.unwrap();
    world.host.requests();
    world.settle().await;
    assert_eq!(world.numbers(second).await, [1]);
}

#[tokio::test]
async fn reading_details_does_not_put_off_a_list_that_is_needed_now() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.host.put(open(2, "b", "2", &world.clock));
    assert_eq!(world.queue.step().await.unwrap(), Step::Asked);

    let queue = Queue::new(world.hub.store.clone(), world.host.clone());
    world.host.hold();
    let asking = tokio::spawn(async move { queue.step().await.unwrap() });
    world.host.until_held().await;
    world.publish(worker, "b", "2").await;
    world.host.release();
    asking.await.unwrap();
    world.settle().await;
    assert_eq!(world.numbers(worker).await, [1, 2]);
}

#[tokio::test]
async fn both_names_of_a_renamed_line_count() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "old", "1").await;
    world.publish(worker, "new", "2").await;
    world.host.put(open(1, "old", "theirs", &world.clock));
    world.host.put(open(2, "new", "2", &world.clock));
    world.settle().await;
    assert_eq!(world.numbers(worker).await, [1, 2]);
}

#[tokio::test]
async fn a_line_can_be_used_again_after_a_merge() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(MINUTE).await;
    world.host.close(1, PullState::Merged);
    world.pass(10 * MINUTE).await;
    world.host.put(open(2, "a", "someone-else", &world.clock));
    let other = world.worker().await;
    world.publish(other, "b", "9").await;
    world.pass(MINUTE).await;
    assert_eq!(world.numbers(worker).await, [1], "someone else's work");

    world.publish(worker, "a", "2").await;
    world.host.put(open(3, "a", "2", &world.clock));
    world.pass(MINUTE).await;
    assert!(world.numbers(worker).await.contains(&3));
}

#[tokio::test]
async fn one_from_a_fork_is_found_where_it_was_opened() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.fork("them/app", "me/app");
    world.publish(worker, "a", "1").await;
    world.host.put_in("them/app", open(7, "a", "newer", &world.clock));
    let mut same_name = open(8, "a", "x", &world.clock);
    same_name.summary.from = Some("other/app".into());
    world.host.put_in("them/app", same_name);
    world.settle().await;
    assert_eq!(world.found(worker).await, [("them/app".into(), 7)]);
}

#[tokio::test]
async fn work_without_a_line_is_found_by_its_commit() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish_to(worker, "me/app", None, "1").await;
    world.host.put(open(1, "made-by-a-tool", "1", &world.clock));
    world.host.put(open(2, "other", "2", &world.clock));
    world.settle().await;
    assert_eq!(world.numbers(worker).await, [1]);
}

#[tokio::test]
async fn workers_on_one_line_share_its_pull_request() {
    let mut world = World::new().await;
    let (a, b) = (world.worker().await, world.worker().await);
    world.publish(a, "both", "1").await;
    world.host.put(open(1, "both", "1", &world.clock));
    world.settle().await;
    world.host.update(1, |details| details.summary.commit = "2".into());
    world.publish(b, "both", "2").await;
    world.settle().await;
    assert_eq!((world.numbers(a).await, world.numbers(b).await), (vec![1], vec![1]));
    assert_eq!(world.pull(1).await.links.len(), 2);
}

#[tokio::test]
async fn several_repositories_of_one_worker_count() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.publish_to(worker, "me/site", Some("a"), "2").await;
    world.host.put(open(1, "a", "1", &world.clock));
    let mut site = open(1, "a", "2", &world.clock);
    site.summary.from = Some("me/site".into());
    world.host.put_in("me/site", site);
    world.settle().await;
    assert_eq!(world.found(worker).await, [("me/app".into(), 1), ("me/site".into(), 1)]);
}

#[tokio::test]
async fn an_address_with_the_old_name_of_a_repository_works() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.rename("me/before", "me/app");
    world.publish_to(worker, "me/before", Some("a"), "1").await;
    world.host.put(open(1, "a", "newer", &world.clock));
    world.settle().await;
    assert_eq!(world.found(worker).await, [("me/app".into(), 1)]);
    world.host.requests();
    world.publish_to(worker, "me/before", Some("b"), "2").await;
    world.host.put(open(2, "b", "2", &world.clock));
    world.settle().await;
    assert_eq!(world.numbers(worker).await, [1, 2]);
    let asked = world.host.requests();
    assert!(asked.iter().all(|request| !request.contains("before")), "{asked:?}");
}

#[tokio::test]
async fn an_unknown_code_host_is_left_alone() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish_at(worker, "ssh://elsewhere.example/a", Some("a"), "1").await;
    assert_eq!(world.settle().await, None);
    world.pass(Duration::from_hours(1)).await;
    assert_eq!(world.host.requests(), [""; 0]);
}

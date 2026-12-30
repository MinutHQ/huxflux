//! What workers are told about their pull requests, and that they are told once.

use crate::support::{MINUTE, Worker, World, comment, open};
use huxflux_policy::Caller;
use huxflux_pulls::{CheckState, PullState, link_pull, refresh_pull};

/// A worker with a pull request that was read a minute ago.
async fn with_pull() -> (World, Worker) {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(MINUTE).await;
    (world, worker)
}

#[tokio::test]
async fn a_failed_check_is_told_once_for_each_commit() {
    let (mut world, worker) = with_pull().await;
    world.host.check(1, "test", CheckState::Failed);
    world.pass(5 * MINUTE).await;
    let text = world.told(worker).await;
    let start = "News about change request #1 \"Change 1\" (a): https://code.example/me/app/-/1";
    assert!(text.starts_with(start) && text.contains("Check \"test\" failed on 1"), "{text}");
    world.host.check(1, "test", CheckState::Pending);
    world.pass(MINUTE).await;
    world.host.check(1, "test", CheckState::Failed);
    world.pass(30 * MINUTE).await;
    world.assert_not_told().await;

    world.host.update(1, |details| {
        details.summary.commit = "2".into();
        details.checks.clear();
    });
    world.host.check(1, "test", CheckState::Failed);
    world.pass(5 * MINUTE).await;
    assert!(world.told(worker).await.contains("failed on 2"));
    world.assert_not_told().await;
}

#[tokio::test]
async fn news_of_two_pull_requests_are_two_messages() {
    let (mut world, worker) = with_pull().await;
    world.publish(worker, "b", "2").await;
    world.host.put(open(2, "b", "2", &world.clock));
    world.pass(MINUTE).await;
    world.host.check(1, "test", CheckState::Failed);
    world.host.check(2, "test", CheckState::Failed);
    world.pass(20 * MINUTE).await;
    let mut both = [world.told(worker).await, world.told(worker).await];
    both.sort();
    assert!(both[0].contains("#1 ") && both[1].contains("#2 "), "{both:?}");
}

#[tokio::test]
async fn an_answer_that_is_late_or_repeated_changes_nothing() {
    let (mut world, worker) = with_pull().await;
    world.host.check(1, "old", CheckState::Failed);
    let old = world.host.details_of_now();
    world.host.repeat(Some(old.clone()));
    world.pass(5 * MINUTE).await;
    assert!(world.told(worker).await.contains("\"old\""));

    // The list is newer than the details, which still are the old ones.
    let new = comment("new", "ann", &world.clock);
    world.host.update(1, |details| {
        details.summary.title = "Better".into();
        details.comments.push(new);
    });
    world.pass(20 * MINUTE).await;
    assert_eq!(world.pull(1).await.summary.unwrap().title, "Better");
    world.assert_not_told().await;
    world.host.repeat(None);
    world.pass(20 * MINUTE).await;
    let text = world.told(worker).await;
    assert!(text.contains("about new") && !text.contains("\"old\""), "{text}");

    world.host.repeat(Some(old));
    world.pass(20 * MINUTE).await;
    let id = world.id(1).await;
    let pull = world.hub.read(move |connection| huxflux_pulls::pull(connection, id)).await;
    assert_eq!(pull.comments.len(), 1, "what is newer stays");
}

#[tokio::test]
async fn an_agent_that_works_is_told_afterwards() {
    let (mut world, worker) = with_pull().await;
    let (agent, text) = (worker.agent, "work".to_owned());
    let new = huxflux_agents::NewMessage {
        text,
        files: Vec::new(),
        delivery: huxflux_agents::Delivery::NextTurn,
        key: None,
    };
    world.hub.write(move |tx| huxflux_agents::send_message(tx, Caller::User, agent, new)).await.unwrap();
    world.host.check(1, "test", CheckState::Failed);
    world.pass(5 * MINUTE).await;
    assert_eq!(world.waiting(worker).await, 2);
    assert_eq!(world.told(worker).await, "work");
    assert!(world.told(worker).await.contains("\"test\""));
}

#[tokio::test]
async fn what_was_said_before_the_work_began_is_not_news() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    let old = comment("old", "ann", &world.clock);
    world.host.put(open(1, "a", "0", &world.clock));
    world.host.update(1, |details| details.comments.push(old));
    world.pass(MINUTE).await;
    let address = world.hosts().find("https://code.example/me/app/-/1").unwrap();
    world.hub.write(move |tx| link_pull(tx, Caller::User, worker.agent, address)).await.unwrap();
    world.pass(MINUTE).await;
    world.assert_not_told().await;
    let new = comment("new", "ann", &world.clock);
    world.host.update(1, |details| details.comments.push(new));
    world.pass(5 * MINUTE).await;
    let text = world.told(worker).await;
    assert!(text.contains("about new") && !text.contains("about old"), "{text}");
}

#[tokio::test]
async fn nothing_is_told_about_a_closed_one_but_apps_see_it() {
    let (mut world, _) = with_pull().await;
    world.host.check(1, "test", CheckState::Failed);
    world.host.close(1, PullState::Closed);
    world.pass(20 * MINUTE).await;
    let id = world.id(1).await;
    world.hub.write(move |tx| refresh_pull(tx, Caller::User, id)).await.unwrap();
    world.settle().await;
    world.assert_not_told().await;
    let pull = world.pull(1).await;
    assert_eq!((pull.summary.unwrap().state, pull.attention.len()), (PullState::Closed, 0));
}

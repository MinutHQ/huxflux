//! What people and agents write is on both sides once.

use crate::support::{Fault, MINUTE, User, World};
use huxflux_policy::{Caller, Subject};
use huxflux_tasks::{Progress, finish_task};
use huxflux_trackers::{Sends, TrackerErrorKind};

#[tokio::test]
async fn each_comment_is_copied_once() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.own.say("id-1", "Ann", "Hello");
    world.own.say("id-1", "me", "Written in the tracker");
    world.write(id, User, "Written here").await;
    world.pass(30 * MINUTE).await;
    let mut here = world.comments(id).await;
    here.sort();
    assert_eq!(here, ["issue:Ann: Hello", "issue:me: Written in the tracker", "user: Written here"]);
    assert_eq!(world.own.said(), ["Ann: Hello", "me: Written in the tracker", "me: Written here"]);
}

#[tokio::test]
async fn what_agents_write_stays_here_unless_the_user_wants_it() {
    for (agent_comments, expected) in [(false, vec![]), (true, vec!["me: An agent wrote:\n\nHalf done"])] {
        let world = World::with(Vec::new(), Sends { agent_comments, ..Sends::default() }).await;
        let id = world.linked("WEB-1").await;
        let agent = world.start(id).await;
        world.write(id, Caller::Agent(Subject { agent, project: None }), "Half done").await;
        world.pass(5 * MINUTE).await;
        assert_eq!(world.own.said(), expected);
    }
}

#[tokio::test]
async fn one_whose_answer_was_lost_is_not_sent_again() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.write(id, User, "Once").await;
    world.own.fail(&[Fault::Lost]);
    world.pass(5 * MINUTE).await;
    assert_eq!(world.own.said(), ["me: Once"]);
    assert_eq!(world.comments(id).await, ["user: Once"], "and doesn't come back as another one");
}

#[tokio::test]
async fn one_that_did_not_arrive_is_sent_again() {
    for kind in [TrackerErrorKind::Unavailable, TrackerErrorKind::RateLimited { until_ms: None }] {
        let world = World::new().await;
        let id = world.linked("WEB-1").await;
        // The same words from before don't count as this one.
        world.write(id, User, "Again").await;
        world.settle().await;
        world.write(id, User, "Again").await;
        world.own.fail(&[Fault::Error(kind)]);
        world.pass(10 * MINUTE).await;
        assert_eq!(world.own.said(), ["me: Again", "me: Again"], "{kind:?}");
    }
}

#[tokio::test]
async fn one_that_is_refused_does_not_hold_up_the_next() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.own.fail(&[Fault::Error(TrackerErrorKind::Refused)]);
    world.write(id, User, "Bad").await;
    world.settle().await;
    assert_eq!(world.task(id).await.task.issue.unwrap().problem.as_deref(), Some("No."));
    world.write(id, User, "Good").await;
    world.pass(10 * MINUTE).await;
    assert_eq!(world.own.said(), ["me: Good"]);
}

#[tokio::test]
async fn the_result_is_told_once_with_its_pull_requests() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    let agent = world.start(id).await;
    world.publish(agent).await;
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.pass(30 * MINUTE).await;
    let expected = "Done: https://code.example.com/me/app/7";
    assert_eq!(world.own.said(), [format!("me: {expected}")]);
    assert_eq!(world.comments(id).await, [format!("hub: {expected}")]);
}

#[tokio::test]
async fn whoever_finished_the_issue_is_not_told_that_it_is_done() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.own.move_to("id-1", Progress::Done);
    world.pass(30 * MINUTE).await;
    assert_eq!(world.comments(id).await, [""; 0]);
    assert_eq!(world.own.said(), [""; 0]);
}

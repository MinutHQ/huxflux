use std::{collections::HashSet, sync::Arc, time::Duration};

use crate::support::{MOMENT, World};
use huxflux_notifications::{Courier, Failure, Step};
use huxflux_web::Web;
use huxflux_workspaces::Viewers;
use tokio::sync::Notify;

const HOUR: Duration = Duration::from_hours(1);
const LATER: Failure = Failure::Later { message: String::new(), after_ms: None };

#[tokio::test]
async fn every_device_is_told_once_and_the_notification_goes_when_it_is_answered() {
    let mut world = World::new().await;
    world.phone("one").await;
    world.phone("two").await;
    let ann = world.worker("ann").await;
    let question = world.asks(ann, "Which?").await;
    world.pass(MOMENT).await;
    world.pass(HOUR).await;
    for phone in ["one", "two"] {
        assert_eq!(world.phones.heard(phone), ["ann: Which?"]);
    }
    world.answer(question).await;
    world.pass(HOUR).await;
    assert_eq!((world.phones.heard("one"), world.phones.shown().len()), (vec!["(taken back)".into()], 0));
}

#[tokio::test]
async fn what_happens_together_is_one_notification_that_goes_with_the_last_answer() {
    let mut world = World::new().await;
    world.phone("one").await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let first = world.asks(ann, "Which?").await;
    world.pass(MOMENT / 2).await;
    let second = world.asks(bob, "Where?").await;
    world.pass(MOMENT / 2).await;
    assert_eq!(world.phones.heard("one"), ["2 things need you: ann, bob"]);
    world.answer(first).await;
    world.pass(HOUR).await;
    assert_eq!(world.phones.heard("one").len(), 0);
    world.answer(second).await;
    world.settle().await;
    assert_eq!(world.phones.heard("one"), ["(taken back)"]);
}

#[tokio::test]
async fn what_is_answered_at_once_is_never_sent() {
    let mut world = World::new().await;
    world.phone("one").await;
    let ann = world.worker("ann").await;
    let question = world.asks(ann, "Which?").await;
    world.pass(MOMENT / 2).await;
    world.answer(question).await;
    world.pass(HOUR).await;
    assert_eq!(world.phones.heard("one").len(), 0);
}

#[tokio::test]
async fn an_agent_that_has_finished_is_news_until_it_works_again() {
    let mut world = World::new().await;
    world.phone("one").await;
    let ann = world.worker("ann").await;
    let turn = world.start(ann).await;
    world.finish(turn).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["ann: It has finished."]);
    world.start(ann).await;
    world.settle().await;
    assert_eq!(world.phones.heard("one"), ["(taken back)"]);
}

#[tokio::test]
async fn nothing_is_sent_about_what_the_user_looks_at() {
    let mut world = World::new().await;
    world.phone("one").await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let first = world.start(bob).await;
    world.finish(first).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["bob: It has finished."]);

    let working = world.start(ann).await;
    let looking = world.lookers.look(HashSet::from([ann, bob]));
    world.settle().await;
    assert_eq!(world.phones.heard("one"), ["(taken back)"], "the user has seen it");
    world.ask(working, "Which?").await;
    world.pass(MOMENT).await;
    drop(looking);
    world.pass(HOUR).await;
    assert_eq!(world.phones.heard("one").len(), 0, "also not once the user looks away");
}

#[tokio::test]
async fn a_chat_that_is_only_open_somewhere_is_announced() {
    let mut world = World::new().await;
    world.phone("one").await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let (asks_ann, asks_bob) = (world.start(ann).await, world.start(bob).await);
    let web = Web::new(world.hub.store.clone());
    let open = vec![world.workspace(ann).await, world.workspace(bob).await];
    let _showing = Viewers::new(Duration::ZERO).show(&web, open).await.unwrap();
    let _looking = world.lookers.look(HashSet::from([bob]));
    world.ask(asks_ann, "Which?").await;
    world.ask(asks_bob, "Where?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["ann: Which?"], "its files are live, but nobody looks at it");
}

#[tokio::test]
async fn a_failed_message_is_tried_again_with_what_waits_then() {
    let mut world = World::new().await;
    world.phone("one").await;
    world.phones.fail([LATER, Failure::Later { message: "Busy".into(), after_ms: Some(60_000) }]);
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let first = world.asks(ann, "Which?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one").len(), 1);
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one").len(), 1);
    world.pass(Duration::from_secs(59)).await;
    assert_eq!(world.phones.heard("one").len(), 0, "it was asked to wait a minute");
    assert_eq!(world.devices().await[0].problem.as_deref(), Some("Busy"));
    // It may have arrived although it failed, so what is new gets its own.
    world.asks(bob, "Where?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["ann: Which?", "bob: Where?"]);
    assert_eq!((world.phones.shown().len(), world.devices().await[0].problem.clone()), (2, None));
    world.answer(first).await;
    world.settle().await;
    assert_eq!(world.phones.shown(), ["bob: Where?"]);
}

#[tokio::test]
async fn a_message_that_seemed_to_fail_is_taken_back_too() {
    let mut world = World::new().await;
    world.phone("one").await;
    world.phones.fail([LATER]);
    let ann = world.worker("ann").await;
    let question = world.asks(ann, "Which?").await;
    world.pass(MOMENT).await;
    world.answer(question).await;
    world.pass(HOUR).await;
    assert_eq!((world.phones.shown().len(), world.phones.heard("one").len()), (0, 2));
}

#[tokio::test]
async fn a_device_that_never_answers_is_given_up() {
    let mut world = World::new().await;
    world.phone("one").await;
    world.phones.fail(vec![LATER; 100]);
    let ann = world.worker("ann").await;
    world.asks(ann, "Which?").await;
    for _ in 0..48 {
        world.pass(HOUR).await;
    }
    assert_eq!(world.phones.heard("one").len(), 8);
    assert_eq!(world.settle().await, None);
}

#[tokio::test]
async fn what_a_service_leaves_out_is_neither_repeated_nor_a_problem() {
    let mut world = World::new().await;
    world.phone("one").await;
    let ann = world.worker("ann").await;
    let question = world.asks(ann, "Which?").await;
    world.settle().await;
    world.clock.advance(MOMENT);
    world.settle().await;
    world.phones.fail([Failure::Skipped { message: "too many".into() }]);
    world.answer(question).await;
    for _ in 0..3 {
        world.pass(HOUR).await;
    }
    let heard = world.phones.heard("one");
    assert_eq!(heard.iter().filter(|text| *text == "(taken back)").count(), 1, "{heard:?}");
    assert_eq!(world.devices().await[0].problem, None);
    assert_eq!(world.settle().await, None);
}

#[tokio::test]
async fn a_restart_repeats_nothing_and_misses_nothing() {
    let mut world = World::new().await;
    world.phone("one").await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let first = world.asks(ann, "Which?").await;
    world.settle().await;
    world.clock.advance(MOMENT);
    // The hub ends after the message left, and before it knows whether it arrived.
    *world.phones.held.lock().unwrap() = Some(Arc::new(Notify::new()));
    tokio::select! {
        _ = world.courier.step() => panic!("it should still be on its way"),
        () = world.phones.arrived.notified() => {}
    }
    world.asks(bob, "Where?").await;
    world.courier =
        Courier::start(world.hub.store.clone(), world.ways.clone(), world.lookers.clone()).await.unwrap();
    world.pass(MOMENT).await;
    world.pass(HOUR).await;
    assert_eq!(world.phones.heard("one"), ["ann: Which?", "bob: Where?"]);
    world.answer(first).await;
    world.settle().await;
    assert_eq!(world.phones.shown(), ["bob: Where?"]);
}

#[tokio::test]
async fn something_answered_while_its_message_is_on_its_way_is_taken_back() {
    let mut world = World::new().await;
    world.phone("one").await;
    let ann = world.worker("ann").await;
    let question = world.asks(ann, "Which?").await;
    world.settle().await;
    world.clock.advance(MOMENT);
    let held = Arc::new(Notify::new());
    *world.phones.held.lock().unwrap() = Some(Arc::clone(&held));
    let answer = async {
        world.phones.arrived.notified().await;
        world.answer(question).await;
        held.notify_one();
    };
    let (step, ()) = tokio::join!(world.courier.step(), answer);
    assert_eq!(step.unwrap(), Step::Worked);
    world.settle().await;
    assert_eq!(world.phones.heard("one"), ["ann: Which?", "(taken back)"]);
}

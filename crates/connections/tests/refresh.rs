use crate::support::{World, form, rights, work};
use huxflux_access::Rights;
use huxflux_connections::State;
use huxflux_protocol::{Outcome, TURN_TOKENS, TokenUse, TurnTokens};

#[tokio::test]
async fn news_comes_once_for_each_change() {
    let mut world = World::new().await;
    let (_, turn) = world.working("Go").await;
    world.refresh().await;
    assert_eq!(world.news().await, ["request.changed"], "it no longer waits for its turn");
    world.refresh().await;
    world.asks(turn, form("Which one?")).await;
    world.refresh().await;
    world.refresh().await;
    let asked = ["request.changed", "request.changed", "request.needs_input"];
    assert_eq!(world.news().await, asked);
    world.finish(turn, "Done").await;
    world.refresh().await;
    world.refresh().await;
    assert_eq!(world.news().await[3..], ["request.changed", "request.finished"]);
}

#[tokio::test]
async fn an_end_stays_whatever_happens_later() {
    let mut world = World::new().await;
    let (id, turn) = world.working("Go").await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    let changed = world.load(id).await.request.changed_at_ms;
    world.take_back().await;
    world.catch_up().await;
    let done = world.load(id).await;
    assert_eq!((done.state, done.request.changed_at_ms), (State::Completed, changed));
}

#[tokio::test]
async fn work_waits_without_tokens_and_goes_on_with_more() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (_, turn) = world.working("Go").await;
    let second = world.ask(work("Next")).await.unwrap();
    world.runner.say(TURN_TOKENS, &TurnTokens { turn, used: TokenUse::of(100, Some(0)) }).await;
    world.prepare().await;
    assert!(world.runner.pending().await.is_empty(), "nothing starts");
    assert_eq!(world.ask(work("More")).await, Err("tokens_used_up"));
    let waiting = world.load(second).await;
    assert!(waiting.told.needs_user, "{waiting:?}");
    world.allow(Rights { tokens: 1000, ..rights(world.machine) }).await;
    world.catch_up().await;
    world.started().await;
    assert!(!world.load(second).await.told.needs_user);
    world.end(turn, Outcome::Finished).await;
}

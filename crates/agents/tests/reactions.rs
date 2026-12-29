#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_agents::{Activity, transcript};
use huxflux_kernel::EntryId;
use huxflux_protocol::{
    Outcome, RUNNING, Running, STOP_TURN, StopTurn, TURN_ENTRY, TURN_TEXT, TurnEntry, TurnStarted, TurnText,
};
use serde_json::json;
use support::{activity, end, hub, load, message_state, next_start, ready_agent, say, start, working_agent};

#[tokio::test]
async fn an_unreachable_machine_does_not_mean_stopped() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    hub.write(huxflux_machines::disconnect_all).await.unwrap();
    assert_eq!(activity(&hub, agent).await, Activity::Unreachable);
    runner.reconnect(&hub).await;
    runner.say(RUNNING, &Running { turns: vec![turn] }).await;
    assert_eq!(activity(&hub, agent).await, Activity::Working);
}

#[tokio::test]
async fn a_turn_that_died_with_its_machine_ends_and_the_queue_continues() {
    let hub = hub();
    let (agent, mut runner, _) = working_agent(&hub).await;
    say(&hub, agent, "next").await;
    runner.reconnect(&hub).await;
    runner.say(RUNNING, &Running { turns: vec![] }).await;
    start(&mut runner, "next").await;
}

#[tokio::test]
async fn a_turn_that_has_not_arrived_yet_is_not_lost() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let message = say(&hub, agent, "a").await;
    runner.reconnect(&hub).await;
    runner.say(RUNNING, &Running { turns: vec![] }).await;
    assert_eq!(activity(&hub, agent).await, Activity::Starting);
    start(&mut runner, "a").await;
    assert_eq!(message_state(&hub, message).await, "delivered");
}

#[tokio::test]
async fn a_turn_the_hub_has_ended_is_stopped_on_the_machine() {
    let hub = hub();
    let (_, mut runner, turn) = working_agent(&hub).await;
    end(&mut runner, turn, Outcome::Finished).await;
    runner.say(RUNNING, &Running { turns: vec![turn] }).await;
    let (_, stop) = runner.expect::<StopTurn>(STOP_TURN).await;
    assert_eq!(stop.turn, turn);
}

#[tokio::test]
async fn output_is_kept_in_order_and_the_conversation_continues() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let first = hub.read(move |connection| transcript(connection, agent, None, 1)).await[0].id;
    let entry =
        |id, text: &str| TurnEntry { turn, id, kind: "text".into(), content: json!({ "text": text }) };
    let (a, b, unknown) = (EntryId::generate(), EntryId::generate(), EntryId::generate());
    let more = |id, text: &str| TurnText { turn, id, text: text.into() };
    runner.say(TURN_ENTRY, &entry(a, "wrong")).await;
    runner.say(TURN_TEXT, &more(a, " text")).await;
    runner.say(TURN_ENTRY, &entry(a, "a")).await;
    runner.say(TURN_ENTRY, &entry(first, "the user's message can't be replaced")).await;
    runner.say(TURN_TEXT, &more(unknown, "skipped")).await;
    runner.say(TURN_ENTRY, &entry(b, "b")).await;
    for text in [" and", " more \"b\""] {
        runner.say(TURN_TEXT, &more(b, text)).await;
    }
    end(&mut runner, turn, Outcome::Finished).await;
    runner.say(TURN_ENTRY, &entry(EntryId::generate(), "too late")).await;

    let newest = hub.read(move |connection| transcript(connection, agent, None, 2)).await;
    let texts: Vec<_> = newest.iter().map(|entry| entry.content["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["b and more \"b\"", "a"]);
    let before = newest.last().map(|entry| entry.position);
    let older = hub.read(move |connection| transcript(connection, agent, before, 10)).await;
    let older: Vec<_> = older.iter().map(|entry| &entry.content["text"]).collect();
    assert_eq!(older, ["first"]);

    say(&hub, agent, "more").await;
    let (_, next) = next_start(&mut runner).await;
    assert_eq!(next.session.as_deref(), Some("session-1"));
}

#[tokio::test]
async fn another_machine_cannot_speak_for_the_agent() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "a").await;
    let (command, sent) = next_start(&mut runner).await;
    let mut other = hub.connect(hub.pair().await).await;
    other.done(command, &TurnStarted { session: Some("stolen".into()) }).await;
    end(&mut other, sent.turn, Outcome::Finished).await;
    other.say(RUNNING, &Running { turns: vec![] }).await;
    assert_eq!(load(&hub, agent).await.activity, Activity::Starting);
}

/// A runner with a fault must not make the hub send the same command forever.
#[tokio::test]
async fn a_reply_that_makes_no_sense_is_not_asked_for_again() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "a").await;
    let (command, _) = next_start(&mut runner).await;
    runner.done(command, &json!("nonsense")).await;
    runner.reconnect(&hub).await;
    assert_eq!(runner.pending().await, []);
}

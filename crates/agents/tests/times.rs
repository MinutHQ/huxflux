use std::time::Duration;

use crate::support::{end, hub_at, load, ready_agent, say, start};
use huxflux_agents::{NewCopy, TurnState, copy_agent, go_back, transcript, turns};
use huxflux_kernel::EntryId;
use huxflux_policy::Caller;
use huxflux_protocol::{Failure, Outcome, TURN_ENTRY, TurnEntry};
use huxflux_store::Clock;
use serde_json::json;

/// Apps sort their list of chats by this, and show when something was said.
#[tokio::test]
async fn a_chat_says_when_something_last_happened_in_it() {
    let clock = Clock::stopped_at("2026-03-02T07:00:00Z".parse().unwrap());
    let hub = hub_at(clock.clone());
    let begun = clock.now().as_millisecond();
    let (agent, mut runner) = ready_agent(&hub).await;
    assert_eq!(load(&hub, agent).await.active_at_ms, Some(begun), "nothing was said yet");

    clock.advance(Duration::from_secs(1));
    say(&hub, agent, "Hi").await;
    let turn = start(&mut runner, "Hi").await;
    clock.advance(Duration::from_secs(1));
    let entry =
        TurnEntry { turn, id: EntryId::generate(), kind: "text".into(), content: json!({ "text": "Yes?" }) };
    runner.say(TURN_ENTRY, &entry).await;
    assert_eq!(load(&hub, agent).await.active_at_ms, Some(begun + 2000));
    clock.advance(Duration::from_secs(1));
    end(&mut runner, turn, Outcome::Finished).await;
    assert_eq!(load(&hub, agent).await.active_at_ms, Some(begun + 3000));

    let all = hub.read(move |connection| transcript(connection, agent, None, 10)).await;
    let times: Vec<_> = all.iter().map(|entry| (entry.kind.as_str(), entry.at_ms)).collect();
    assert_eq!(times, [("text", Some(begun + 2000)), ("message", Some(begun + 1000))]);
    let events = hub.events_about(&format!("agent:{agent}")).await;
    let added = events.iter().filter(|event| *event == "entry.added").count();
    assert_eq!(added, 2, "a message is part of the transcript like everything else: {events:?}");
}

#[tokio::test]
async fn each_turn_says_when_it_began_and_how_and_when_it_ended() {
    let clock = Clock::stopped_at("2026-03-02T07:00:00Z".parse().unwrap());
    let hub = hub_at(clock.clone());
    let begun = clock.now().as_millisecond();
    let (agent, mut runner) = ready_agent(&hub).await;
    let listed =
        async |before, limit| hub.read(move |connection| turns(connection, agent, before, limit)).await;
    assert_eq!(listed(None, 10).await, []);

    let first = say(&hub, agent, "one").await;
    let one = start(&mut runner, "one").await;
    let now = &listed(None, 10).await[0];
    assert_eq!((now.id, now.message, now.state), (one, first, TurnState::Working));
    assert_eq!((now.started_at_ms, now.ended_at_ms), (Some(begun), None));
    clock.advance(Duration::from_secs(5));
    end(&mut runner, one, Outcome::Finished).await;
    clock.advance(Duration::from_secs(1));
    let second = say(&hub, agent, "two").await;
    let two = start(&mut runner, "two").await;
    clock.advance(Duration::from_secs(2));
    let failure = Failure { code: "harness_failed".into(), message: "Overloaded.".into() };
    end(&mut runner, two, Outcome::Failed(failure.clone())).await;

    let all = listed(None, 10).await;
    let times: Vec<_> = all.iter().map(|turn| (turn.id, turn.started_at_ms, turn.ended_at_ms)).collect();
    let at = |seconds: i64| Some(begun + seconds * 1000);
    assert_eq!(times, [(two, at(6), at(8)), (one, at(0), at(5))]);
    assert_eq!((all[0].state, all[0].failure.as_ref()), (TurnState::Failed, Some(&failure)));
    assert_eq!(listed(None, 1).await, all[..1]);
    assert_eq!(listed(Some(two), 10).await, all[1..]);

    // The event has the same, so that nobody has to load it.
    let told = hub.news_about(&format!("agent:{agent}")).await;
    let last = told.iter().rfind(|(kind, _)| kind == "turn.changed").unwrap();
    assert_eq!(last.1, serde_json::to_value(&all[0]).unwrap());

    let copied = hub.write(move |tx| copy_agent(tx, Caller::User, agent, NewCopy::default())).await.unwrap();
    let of_the_copy = hub.read(move |connection| turns(connection, copied, None, 10)).await;
    let states: Vec<_> = of_the_copy.iter().map(|turn| (turn.state, turn.started_at_ms)).collect();
    assert_eq!(states, [(TurnState::Failed, None), (TurnState::Finished, None)]);
    hub.write(move |tx| go_back(tx, Caller::User, agent, second, false)).await.unwrap();
    assert_eq!(listed(None, 10).await, all[1..], "it is in the version that the user left");
}

#[tokio::test]
async fn a_tool_and_a_shorter_conversation_say_when_they_were_done() {
    let clock = Clock::stopped_at("2026-03-02T07:00:00Z".parse().unwrap());
    let hub = hub_at(clock.clone());
    let begun = clock.now().as_millisecond();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "go").await;
    let turn = start(&mut runner, "go").await;
    let (slow, quick) = (EntryId::generate(), EntryId::generate());
    let ends = async || {
        let all = hub.read(move |connection| transcript(connection, agent, None, 10)).await;
        let end = |id| all.iter().find(|entry| entry.id == id).and_then(|entry| entry.ended_at_ms);
        (end(slow), end(quick))
    };
    for (id, status, expected) in [
        (slow, "in_progress", (None, None)),
        (slow, "from_the_future", (None, None)),
        (quick, "completed", (None, Some(3000))),
        (slow, "failed", (Some(4000), Some(3000))),
        // More is known about it, but it was done before.
        (slow, "failed", (Some(4000), Some(3000))),
    ] {
        clock.advance(Duration::from_secs(1));
        let content = json!({ "title": "Run", "status": status });
        let kind = if id == slow { "tool_call" } else { "compaction" }.into();
        runner.say(TURN_ENTRY, &TurnEntry { turn, id, kind, content }).await;
        let expected = (expected.0.map(|ms| begun + ms), expected.1.map(|ms| begun + ms));
        assert_eq!(ends().await, expected, "{status}");
    }
    let told = hub.news_about(&format!("agent:{agent}")).await;
    let told: Vec<_> = told.iter().filter(|(kind, _)| kind.starts_with("entry.")).skip(1).collect();
    let told: Vec<_> =
        told.iter().map(|(kind, data)| (kind.as_str(), data["ended_at_ms"].as_i64())).collect();
    let (added, changed) = ("entry.added", "entry.changed");
    let expected = [
        (added, None),
        (changed, None),
        (added, Some(begun + 3000)),
        (changed, Some(begun + 4000)),
        (changed, Some(begun + 4000)),
    ];
    assert_eq!(told, expected);
}

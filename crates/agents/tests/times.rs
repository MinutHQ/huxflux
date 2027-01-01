use std::time::Duration;

use crate::support::{end, hub_at, load, ready_agent, say, start};
use huxflux_agents::transcript;
use huxflux_kernel::EntryId;
use huxflux_protocol::{Outcome, TURN_ENTRY, TurnEntry};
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

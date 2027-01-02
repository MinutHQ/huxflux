use huxflux_agents::{Entry, NewCopy, copy_agent, go_back, open_version, pin_entry, pins, transcript};
use huxflux_kernel::{AgentId, EntryId};
use huxflux_policy::Caller;
use huxflux_testkit::Hub;

use crate::support::{as_agent, hub, ready_agent, reply, talk};

async fn pin(hub: &Hub, agent: AgentId, entry: EntryId, is_pinned: bool) -> Result<(), &'static str> {
    hub.write(move |tx| pin_entry(tx, Caller::User, agent, entry, is_pinned))
        .await
        .map_err(|error| error.code())
}

async fn pinned(hub: &Hub, agent: AgentId) -> Vec<Entry> {
    hub.read(move |connection| pins(connection, agent)).await
}

fn texts(entries: &[Entry]) -> Vec<&str> {
    entries.iter().filter_map(|entry| entry.content.get("text")?.as_str()).collect()
}

#[tokio::test]
async fn pinned_entries_are_listed_in_the_order_of_the_chat() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let first = reply(&hub, &mut runner, agent, "One").await;
    let second = reply(&hub, &mut runner, agent, "Two").await;
    for entry in [second, first, second] {
        pin(&hub, agent, entry, true).await.unwrap();
    }
    let all = pinned(&hub, agent).await;
    assert_eq!(texts(&all), ["One", "Two"]);
    assert!(all.iter().all(|entry| entry.pinned_at_ms.is_some()));
    pin(&hub, agent, first, false).await.unwrap();
    pin(&hub, agent, first, false).await.unwrap();
    assert_eq!(texts(&pinned(&hub, agent).await), ["Two"]);
    let chat = hub.read(move |connection| transcript(connection, agent, None, 50)).await;
    assert_eq!(chat.iter().filter(|entry| entry.pinned_at_ms.is_some()).count(), 1);
    let events = hub.events_about(&format!("agent:{agent}")).await;
    let changes = events.iter().filter(|kind| *kind == "entry.pinned").count();
    assert_eq!(changes, 3, "the same again is no news");
}

#[tokio::test]
async fn what_the_user_left_is_not_listed_until_they_return() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (message, _) = talk(&hub, &mut runner, agent, "one").await;
    pin(&hub, agent, message, true).await.unwrap();
    let left = hub.write(move |tx| go_back(tx, Caller::User, agent, message, false)).await.unwrap().unwrap();
    assert_eq!(pinned(&hub, agent).await, []);
    assert_eq!(pin(&hub, agent, message, false).await, Err("entry_not_found"));
    hub.write(move |tx| open_version(tx, Caller::User, agent, left, false)).await.unwrap();
    assert_eq!(texts(&pinned(&hub, agent).await), ["one"]);
}

#[tokio::test]
async fn a_copy_has_its_own() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "Done").await;
    pin(&hub, agent, said, true).await.unwrap();
    let copy = hub.write(move |tx| copy_agent(tx, Caller::User, agent, NewCopy::default())).await.unwrap();
    pin(&hub, agent, said, false).await.unwrap();
    assert_eq!(texts(&pinned(&hub, copy).await), ["Done"]);
}

#[tokio::test]
async fn only_the_user_pins_what_is_there_and_not_too_much() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let entry = reply(&hub, &mut runner, agent, "Done").await;
    assert_eq!(pin(&hub, agent, EntryId::generate(), true).await, Err("entry_not_found"));
    assert_eq!(pin(&hub, AgentId::generate(), entry, true).await, Err("agent_not_found"));
    let by_agent = hub.write(move |tx| pin_entry(tx, as_agent(agent), agent, entry, true)).await;
    assert_eq!(by_agent.map_err(|error| error.code()), Err("user_only"));
    for number in 0..50 {
        talk(&hub, &mut runner, agent, &number.to_string()).await;
    }
    let all = hub.read(move |connection| transcript(connection, agent, None, 200)).await;
    let (some, more) = all.split_at(100);
    for entry in some {
        pin(&hub, agent, entry.id, true).await.unwrap();
    }
    assert_eq!(pin(&hub, agent, more.first().unwrap().id, true).await, Err("too_many_pins"));
}

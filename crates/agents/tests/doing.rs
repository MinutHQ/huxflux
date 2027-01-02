//! What lists say about agents that work, and how often clients hear of it.

use std::time::Duration;

use huxflux_agents::{Doing, DoingService};
use huxflux_kernel::{EntryId, Service, TurnId};
use huxflux_protocol::{Event, Outcome, TURN_ENTRY, TurnEntry};
use huxflux_testkit::{Hub, Runner};
use serde_json::json;
use tokio::{sync::watch, time::timeout};
use tokio_util::sync::CancellationToken;

use crate::support::{end, hub, load, say, start, working_agent};

async fn edit(runner: &mut Runner, turn: TurnId, id: EntryId, path: &str, status: &str) {
    let content = json!({ "kind": "edit", "title": "Edit", "status": status, "rawInput": { "path": path } });
    runner.say(TURN_ENTRY, &TurnEntry { turn, id, kind: "tool_call".into(), content }).await;
}

fn editing(file: &str) -> Doing {
    Doing { kind: Some("edit".into()), text: format!("Editing {file}") }
}

fn service(hub: &Hub, is_on: bool) -> (DoingService, watch::Sender<bool>) {
    let (sender, is_on) = watch::channel(is_on);
    (DoingService { store: hub.store.clone(), is_on }, sender)
}

#[tokio::test]
async fn a_working_agent_says_what_it_does_until_its_turn_ends() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    assert_eq!(load(&hub, agent).await.doing, None);
    let (first, second) = (EntryId::generate(), EntryId::generate());
    edit(&mut runner, turn, first, "src/a.ts", "in_progress").await;
    assert_eq!(load(&hub, agent).await.doing, Some(editing("a.ts")));
    edit(&mut runner, turn, second, "src/b.ts", "in_progress").await;
    edit(&mut runner, turn, first, "src/a.ts", "completed").await;
    assert_eq!(load(&hub, agent).await.doing, Some(editing("b.ts")), "the one that began last");
    end(&mut runner, turn, Outcome::Finished).await;
    assert_eq!(load(&hub, agent).await.doing, None);
    say(&hub, agent, "next").await;
    start(&mut runner, "next").await;
    assert_eq!(load(&hub, agent).await.doing, None, "nothing from an earlier turn");
}

#[tokio::test]
async fn clients_hear_once_of_many_small_things() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let (service, _sender) = service(&hub, true);
    let mut events = hub.store.subscribe();
    service.step().await.unwrap();
    for file in ["a.ts", "b.ts", "c.ts", "b.ts"] {
        edit(&mut runner, turn, EntryId::generate(), file, "in_progress").await;
    }
    service.step().await.unwrap();
    // The same again is no news.
    edit(&mut runner, turn, EntryId::generate(), "b.ts", "in_progress").await;
    service.step().await.unwrap();
    // But a list that was loaded in between has the other one.
    edit(&mut runner, turn, EntryId::generate(), "c.ts", "in_progress").await;
    edit(&mut runner, turn, EntryId::generate(), "b.ts", "in_progress").await;
    service.step().await.unwrap();
    let mut told = Vec::new();
    while let Ok(event) = events.try_recv() {
        if event.kind == "agent.doing_changed" {
            assert_eq!(event.topic, format!("agent:{agent}"));
            told.push(event.data["doing"]["text"].clone());
        }
    }
    assert_eq!(told, ["Editing b.ts", "Editing b.ts"]);
}

#[tokio::test]
async fn the_service_tells_soon_but_only_while_it_is_on() {
    let hub = hub();
    let (_, mut runner, turn) = working_agent(&hub).await;
    let (service, is_on) = service(&hub, false);
    let stop = CancellationToken::new();
    let running = tokio::spawn(Box::new(service).run(stop.clone()));
    let mut events = hub.store.subscribe();
    let mut next = async || loop {
        let event: std::sync::Arc<Event> = events.recv().await.unwrap();
        if event.kind == "agent.doing_changed" {
            return event.data["doing"]["text"].clone();
        }
    };
    edit(&mut runner, turn, EntryId::generate(), "a.ts", "in_progress").await;
    assert!(timeout(Duration::from_millis(400), next()).await.is_err());
    is_on.send_replace(true);
    assert_eq!(timeout(Duration::from_secs(2), next()).await.unwrap(), "Editing a.ts");
    edit(&mut runner, turn, EntryId::generate(), "b.ts", "in_progress").await;
    assert!(timeout(Duration::from_secs(1), next()).await.is_err(), "not so soon after the last time");
    assert_eq!(timeout(Duration::from_secs(5), next()).await.unwrap(), "Editing b.ts");
    stop.cancel();
    running.await.unwrap().unwrap();
}

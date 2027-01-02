use huxflux_agents::NewAgent;
use huxflux_machines::{machines, offer_harnesses};
use huxflux_protocol::KnownHarness;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::support::{Machine, SOON, fake};

/// Returns once the machine has reported whether it has `acme-new`.
async fn offer(machine: &Machine, harnesses: Vec<Value>, is_there: bool) {
    let mut events = machine.hub.store.subscribe();
    machine.hub.write(move |tx| offer_harnesses(tx, harnesses)).await.unwrap();
    let waiting = async {
        while known(machine, "acme-new").await.is_some() != is_there {
            events.recv().await.unwrap();
        }
    };
    timeout(SOON, waiting).await.unwrap();
}

async fn known(machine: &Machine, name: &str) -> Option<KnownHarness> {
    let mut machines = machine.hub.read(machines).await;
    machines.remove(0).harnesses.into_iter().find(|one| one.name == name)
}

#[tokio::test]
async fn an_added_agent_works_also_after_a_restart_until_it_is_taken_away() {
    let mut machine = Machine::start("", |_| {}).await;
    let added = serde_json::to_value(fake("acme-new", "")).unwrap();
    let impostor = json!({ "name": "fake", "title": "Impostor", "program": "/bin/false" });
    let broken = json!({ "name": "acme-broken", "title": 1 });
    offer(&machine, vec![broken, impostor, added], true).await;
    assert!(known(&machine, "acme-new").await.unwrap().installed);
    assert_eq!(known(&machine, "acme-broken").await, None);
    assert_eq!(known(&machine, "fake").await.unwrap().title, "Fake", "this machine's own is never replaced");

    machine.restart().await;
    let agent = machine.try_create(NewAgent { harness: "acme-new".into(), ..machine.new_agent() }).await;
    machine.say(agent, "say hello").await;
    machine.until_texts(agent, &["say hello", "hello"]).await;

    offer(&machine, Vec::new(), false).await;
}

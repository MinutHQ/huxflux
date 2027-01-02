use std::time::Duration;

use serde_json::json;

use crate::support::{Gate, Network, ScriptedHub, Shown, app, keys, until};

const CHAT: &str = "/v1/agents/a/transcript";

fn topics() -> Vec<String> {
    vec!["things".into()]
}

#[tokio::test]
async fn a_chat_is_right_over_a_network_that_breaks_all_the_time() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    for number in 0..70 {
        hub.add(&format!("old{number}"), "before");
    }
    let (_sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    let (following, mut shown) = (this.follow(CHAT.into(), vec![]), Shown::default());
    shown.until(&following, |shown| shown.is_fresh && shown.items.len() == 50).await;
    for number in 0..60 {
        let id = format!("new{number}");
        hub.add(&id, "");
        for word in ["größer ", "und ", "länger 🥾"] {
            // Often in the middle of an event, and even of a letter.
            gate.cut_after(number * 7);
            hub.write(&id, word);
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        if number < 20 {
            let before = hub.asked("/v1/events");
            gate.cut();
            until("it comes back", || hub.asked("/v1/events") > before).await;
        }
    }
    shown.until(&following, |shown| shown.items.first() == hub.entries().first()).await;
    assert_eq!(shown.items, hub.entries()[..shown.items.len()]);
    assert!(shown.items.len() >= 60, "{}", shown.items.len());

    while following.load_older().await.unwrap() {}
    shown.until(&following, |shown| shown.items == hub.entries()).await;
}

#[tokio::test]
async fn a_dead_connection_is_noticed() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    let (sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    let (following, mut shown) = (this.follow("/v1/list".into(), topics()), Shown::default());
    shown.until(&following, |shown| shown.is_fresh).await;
    gate.becomes(Network::Silent);
    hub.set_list(json!([{ "id": "1" }]));
    until("it sees that nothing comes", || this.state() != connected()).await;
    gate.becomes(Network::Fine);
    shown.until(&following, |shown| shown.items.len() == 1).await;

    gate.becomes(Network::Away);
    until("it sees that the network is gone", || this.state() != connected()).await;
    hub.set_list(json!([]));
    gate.becomes(Network::Fine);
    sdk.network_changed();
    shown.until(&following, |shown| shown.items.is_empty()).await;
    assert_eq!(this.state(), connected());
}

fn connected() -> huxflux_sdk::HubState {
    huxflux_sdk::HubState::Connected { through_relay: false }
}

/// After each of these, something may be missing. So everything is loaded again.
#[tokio::test]
async fn what_cannot_be_followed_is_loaded_again() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (following, mut shown) = (this.follow(CHAT.into(), vec![]), Shown::default());
    shown.until(&following, |shown| shown.is_fresh).await;
    let wrong = [
        "event: reset\ndata: {}\n\n",
        "event: entry.added\ndata: {\"seq\":\n\n",
        "data: \u{1}\nevent: x\n\n",
    ];
    for (number, wrong) in wrong.into_iter().enumerate() {
        // Nobody hears of this entry.
        hub.now().entries.insert(0, json!({ "id": number.to_string(), "position": number, "content": {} }));
        hub.say(wrong);
        shown.until(&following, |shown| shown.items.len() == number + 1).await;
    }
    hub.now().entries.clear();
    hub.go_back_to(0);
    shown.until(&following, |shown| shown.items.is_empty()).await;
    hub.add("after", "it goes on");
    shown.until(&following, |shown| shown.items == hub.entries()).await;
}

#[tokio::test]
async fn what_a_later_hub_adds_is_no_problem() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (following, mut shown) = (this.follow(CHAT.into(), vec![]), Shown::default());
    shown.until(&following, |shown| shown.is_fresh).await;
    let asked = hub.asked(CHAT);
    hub.happen("moon", "moon.rose", &json!([1]), |_| {});
    hub.happen("agent:a", "mood.changed", &json!(null), |_| {});
    hub.happen("agent:a", "entry.glowed", &json!({ "id": "one" }), |_| {});
    let entry = json!({ "id": "one", "position": 1, "new": {}, "content": { "type": "hologram" } });
    hub.happen("agent:a", "entry.added", &entry, |now| now.entries.push(entry.clone()));
    shown.until(&following, |shown| shown.items == hub.entries()).await;
    assert_eq!(hub.asked(CHAT), asked);
}

#[tokio::test]
async fn a_quick_agent_does_not_flood_the_app() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (chat, mut shown) = (this.follow(CHAT.into(), vec![]), Shown::default());
    let (list, mut things) = (this.follow("/v1/list".into(), topics()), Shown::default());
    shown.until(&chat, |shown| shown.is_fresh).await;
    things.until(&list, |things| things.is_fresh).await;
    hub.add("one", "");
    for number in 0..20_000 {
        hub.write("one", "word ");
        if number % 100 == 0 {
            hub.set_list(json!([{ "id": "1", "number": number }]));
        }
    }
    shown.until(&chat, |shown| shown.items == hub.entries()).await;
    things.until(&list, |things| things.items.iter().any(|thing| thing["number"] == 19_900)).await;
    assert!(shown.updates < 400, "{} updates", shown.updates);
    assert!(hub.asked("/v1/list") < 60, "{} requests", hub.asked("/v1/list"));
}

/// An app that is open for weeks and looks at a chat that never ends.
#[tokio::test]
async fn an_endless_chat_does_not_fill_the_memory() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (following, mut shown) = (this.follow(CHAT.into(), vec![]), Shown::default());
    shown.until(&following, |shown| shown.is_fresh).await;
    for number in 0..3000 {
        hub.add(&number.to_string(), "text");
    }
    shown.until(&following, |shown| shown.items.first() == hub.entries().first()).await;
    assert!(shown.items.len() <= 1100, "{}", shown.items.len());
}

#[tokio::test]
async fn a_refusal_is_told_once_and_can_pass() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    hub.now().list_refusal = Some((404, "thing_not_found"));
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (following, mut shown) = (this.follow("/v1/list".into(), topics()), Shown::default());
    shown.until(&following, |shown| !shown.problems.is_empty()).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!((shown.problems.as_slice(), hub.asked("/v1/list")), (&["thing_not_found".to_owned()][..], 1));
    hub.now().list_refusal = None;
    hub.set_list(json!({ "not": "a list" }));
    shown.until(&following, |shown| shown.whole == json!({ "not": "a list" })).await;
}

#[tokio::test]
async fn an_app_that_nobody_looks_at_hears_nothing() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (following, mut shown) = (this.follow("/v1/list".into(), topics()), Shown::default());
    shown.until(&following, |shown| shown.is_fresh).await;
    sdk.set_active(false);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let asked = hub.asked("/v1/list");
    hub.set_list(json!([{ "id": "1" }]));
    let key = this.send("POST".into(), "/v1/do/it".into(), None).await.unwrap();
    assert_eq!(this.outcome(key).await.unwrap(), r#"{"did":"it"}"#, "commands still go");
    assert_eq!(hub.asked("/v1/list"), asked);
    sdk.set_active(true);
    shown.until(&following, |shown| shown.items.len() == 1).await;
}

#[tokio::test]
async fn what_happens_while_an_answer_is_on_its_way_is_not_lost() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    until("it is connected", || this.state() == connected()).await;
    hub.now().delay = Duration::from_millis(60);
    let (chat, mut entries) = (this.follow(CHAT.into(), vec![]), Shown::default());
    let (list, mut things) = (this.follow("/v1/list".into(), topics()), Shown::default());
    until("both are asked for", || hub.asked(CHAT) * hub.asked("/v1/list") > 0).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    hub.add("one", "at the wrong moment");
    hub.set_list(json!([{ "id": "1" }]));
    entries.until(&chat, |shown| shown.items == hub.entries()).await;
    things.until(&list, |shown| shown.items.len() == 1).await;
}

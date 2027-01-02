//! What an app knows about how new its data is, and what goes on without a window.

use std::time::Duration;

use serde_json::json;
use tokio::time::{sleep, timeout};

use crate::support::{Gate, Network, ScriptedHub, Shown, app, keys, until};

const CHAT: &str = "/v1/agents/a/transcript";
const LIST: &str = "/v1/list";

fn topics() -> Vec<String> {
    vec!["things".into()]
}

#[tokio::test]
async fn a_lost_connection_makes_data_old_until_everything_has_arrived() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    let (_sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    let (chat, mut entries) = (this.follow(CHAT.into(), vec![]), Shown::default());
    let (list, mut things) = (this.follow(LIST.into(), topics()), Shown::default());
    entries.until(&chat, |shown| shown.is_fresh).await;
    things.until(&list, |shown| shown.is_fresh).await;
    let asked = (hub.asked(CHAT), hub.asked(LIST));
    for lost in [Network::Silent, Network::Away] {
        gate.becomes(lost);
        entries.until(&chat, |shown| !shown.is_fresh).await;
        things.until(&list, |shown| !shown.is_fresh).await;
        hub.add(&format!("{lost:?}"), "missed");
        gate.becomes(Network::Fine);
        entries.until(&chat, |shown| shown.is_fresh).await;
        assert_eq!(entries.items, hub.entries(), "fresh means that nothing is missing");
        things.until(&list, |shown| shown.is_fresh).await;
    }
    assert_eq!((hub.asked(CHAT), hub.asked(LIST)), asked, "nothing had to be loaded again");
}

#[tokio::test]
async fn a_copy_stays_old_if_the_hub_refuses_a_newer_one() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    hub.set_list(json!([{ "id": "1" }]));
    let (sdk, this) = app(folder.path(), &keys, &hub.url()).await;
    let (following, mut shown) = (this.follow(LIST.into(), topics()), Shown::default());
    shown.until(&following, |shown| shown.is_fresh).await;
    sdk.end().await;
    drop((sdk, this, following));
    hub.now().list_refusal = Some((403, "not_allowed"));
    let (_sdk, this) = app(folder.path(), &keys, &hub.url()).await;
    let (following, mut shown) = (this.follow(LIST.into(), topics()), Shown::default());
    shown.until(&following, |shown| !shown.problems.is_empty()).await;
    // Longer than the hub needs to say that there is nothing more.
    while let Ok(update) = timeout(Duration::from_millis(300), following.next()).await {
        shown.apply(update.unwrap());
    }
    assert!(!shown.is_fresh);
}

/// An app tells the hub up to where the user has read, and the end of a turn is no entry.
#[tokio::test]
async fn a_chat_says_up_to_which_event_it_is_complete() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (following, mut shown) = (this.follow(CHAT.into(), vec![]), Shown::default());
    shown.until(&following, |shown| shown.is_fresh).await;
    let asked = hub.asked(CHAT);
    hub.add("one", "done");
    hub.happen("agent:a", "turn.changed", &json!({}), |_| {});
    shown.until(&following, |shown| shown.seq == 2).await;
    assert_eq!((&shown.items, hub.asked(CHAT)), (&hub.entries(), asked));
    hub.happen("agent:b", "turn.changed", &json!({}), |_| {});

    // The same while it is being loaded.
    hub.now().delay = Duration::from_millis(60);
    hub.happen("agent:a", "agent.moved", &json!({}), |_| {});
    until("it is loaded again", || hub.asked(CHAT) > asked).await;
    sleep(Duration::from_millis(20)).await;
    hub.happen("agent:a", "turn.changed", &json!({}), |_| {});
    shown.until(&following, |shown| shown.seq == 5).await;
    assert_eq!(hub.asked(CHAT), asked + 1);
}

#[tokio::test]
async fn an_app_can_name_the_events_that_matter() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let matter = vec!["machine.connected".into(), "machine.disconnected".into()];
    let (following, mut shown) = (this.follow(LIST.into(), matter), Shown::default());
    shown.until(&following, |shown| shown.is_fresh).await;
    let asked = hub.asked(LIST);
    for _ in 0..5 {
        hub.happen("machine:m", "machine.command_queued", &json!({}), |_| {});
        sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(hub.asked(LIST), asked);
    hub.happen("machine:m", "machine.connected", &json!({}), |now| now.list = json!([{ "id": "1" }]));
    shown.until(&following, |shown| shown.items.len() == 1).await;
}

#[tokio::test]
async fn what_the_user_looks_at_ends_with_the_window() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let _list = this.follow_in_background(LIST.into(), topics());
    this.show(vec!["wsp_1".into(), "wsp_2".into()]);
    this.looking_at(vec!["agt_1".into()]);
    until("both are said", || hub.followed().ends_with("&show=wsp_1,wsp_2&looking_at=agt_1")).await;
    this.looking_at(vec![]);
    until("it stays open", || hub.followed().ends_with("&show=wsp_1,wsp_2")).await;
    this.looking_at(vec!["agt_1".into()]);
    until("the user is back", || hub.followed().ends_with("&looking_at=agt_1")).await;
    sdk.set_active(false);
    until("nobody looks", || hub.followed().ends_with("&chats=&topics=things")).await;
}

#[tokio::test]
async fn without_a_window_only_what_the_app_chose_goes_on() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    let (sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    let (chat, mut entries) = (this.follow(CHAT.into(), vec![]), Shown::default());
    let (list, mut things) = (this.follow_in_background(LIST.into(), topics()), Shown::default());
    entries.until(&chat, |shown| shown.is_fresh).await;
    things.until(&list, |shown| shown.is_fresh).await;
    sdk.set_active(false);
    entries.until(&chat, |shown| !shown.is_fresh).await;
    hub.add("one", "nobody looks");
    hub.set_list(json!([{ "id": "1" }]));
    things.until(&list, |shown| shown.items.len() == 1).await;
    assert!(things.is_fresh, "it never was old");
    until("only its events are asked for", || hub.followed().ends_with("&chats=&topics=things")).await;

    // Also after the connection was lost, and for what the app begins to follow now.
    gate.cut();
    hub.set_list(json!([]));
    things.until(&list, |shown| shown.items.is_empty() && shown.is_fresh).await;
    drop(list);
    let (list, mut things) = (this.follow_in_background(LIST.into(), topics()), Shown::default());
    hub.set_list(json!([{ "id": "2" }]));
    things.until(&list, |shown| shown.is_fresh && shown.items.len() == 1).await;
    assert!(timeout(Duration::from_millis(50), chat.next()).await.is_err(), "the chat hears nothing");

    let asked = hub.asked(CHAT);
    sdk.set_active(true);
    entries.until(&chat, |shown| shown.is_fresh).await;
    assert_eq!((&entries.items, hub.asked(CHAT)), (&hub.entries(), asked));
}

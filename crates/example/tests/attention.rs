//! What an app needs to say what is new, with the real hub.

use std::{sync::Arc, time::Duration};

use huxflux_sdk::{Following, Hub, HubState, Update};
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::{
    apps::{Memory, open, post_json, state},
    program::Program,
};

/// Shorter than the hub waits before it says that it is still there.
const SOON: Duration = Duration::from_secs(9);

async fn until(following: &Following, done: impl Fn(&Update) -> bool) -> Update {
    let wait = async {
        loop {
            let update = following.next().await.unwrap();
            if done(&update) {
                return update;
            }
        }
    };
    timeout(SOON, wait).await.unwrap()
}

fn state_of(update: &Update) -> (bool, u64) {
    match update {
        Update::Whole { is_fresh, seq, .. } | Update::Changed { is_fresh, seq, .. } => (*is_fresh, *seq),
        Update::Refused(problem) => panic!("{problem}"),
    }
}

async fn get(hub: &Hub, path: &str) -> Value {
    serde_json::from_str::<Value>(&hub.get(path.into()).await.unwrap()).unwrap()["data"].take()
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_window_the_user_hears_who_waits_and_reading_it_is_known() {
    let example = tokio::task::spawn_blocking(|| Program::start(&["--empty"])).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let sdk = open(folder.path(), &Arc::<Memory>::default()).await;
    let hub = sdk.pair(example.value("LINK")).await.unwrap();
    state(&hub, HubState::Connected { through_relay: true }).await;
    let waiting = hub.follow_in_background("/v1/needs-you".into(), vec!["needs-you".into()]);
    until(&waiting, |update| state_of(update).0).await;
    sdk.set_active(false);
    let new = json!({
        "harness": "scripted", "machine": example.value("MACHINE"), "message": { "text": "permission" },
    });
    let agent = post_json(&hub, "/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    let asks = |update: &Update| matches!(update, Update::Whole { json, .. } if json.contains(&agent));
    until(&waiting, asks).await;

    sdk.set_active(true);
    let chat = hub.follow(format!("/v1/agents/{agent}/transcript"), vec![]);
    // Until then it connects again, which can end what was asked before.
    until(&chat, |update| state_of(update).0).await;
    let answer = get(&hub, "/v1/needs-you").await[0]["answers"][0].take();
    let text = |name: &str| answer[name].as_str().unwrap().to_owned();
    let key = hub.send(text("method"), text("address"), Some(answer["body"].to_string())).await.unwrap();
    hub.outcome(key).await.unwrap();
    let is_idle = async || get(&hub, "/v1/agents").await[0]["activity"] == "idle";
    let waits = async {
        while !is_idle().await {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(SOON, waits).await.unwrap();

    let mut seq = 0;
    while let Ok(update) = timeout(Duration::from_millis(500), chat.next()).await {
        seq = state_of(&update.unwrap()).1;
    }
    assert_eq!(get(&hub, "/v1/agents").await[0]["reading"]["unread"], true);
    let read = json!({ "to": seq }).to_string();
    let key = hub.send("POST".into(), format!("/v1/agents/{agent}/read"), Some(read)).await.unwrap();
    hub.outcome(key).await.unwrap();
    assert_eq!(get(&hub, "/v1/agents").await[0]["reading"]["unread"], false, "up to {seq}");

    sdk.network_changed();
    // Both can come as one update if it is back at once.
    let next = until(&chat, |_| true).await;
    if !state_of(&next).0 {
        until(&chat, |update| state_of(update).0).await;
    }
}

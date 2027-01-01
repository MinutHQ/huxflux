//! The SDK of the apps with the real hub, as on a phone away from home.

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{Json, Router, body::Bytes, extract::State, routing::post};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_sdk::{Following, Hub, HubState, Keys, Phone, Result, Sdk, Update, open_notification};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::mpsc, time::timeout};

use crate::program::Program;

#[derive(Default)]
pub(crate) struct Memory(Mutex<Option<Vec<u8>>>);

impl Keys for Memory {
    fn read(&self) -> Result<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn save(&self, secret: Vec<u8>) -> Result<()> {
        *self.0.lock().unwrap() = Some(secret);
        Ok(())
    }
}

/// What an app would show of a chat, newest first.
#[derive(Default)]
struct Shown {
    entries: Vec<Value>,
    updates: usize,
}

impl Shown {
    fn apply(&mut self, update: Update) {
        self.updates += 1;
        let read = |text: &String| serde_json::from_str::<Value>(text).unwrap();
        match update {
            Update::Whole { json, .. } => self.entries = serde_json::from_str(&json).unwrap(),
            Update::Changed { ids, items, texts, .. } => {
                let items: Vec<_> = items.iter().map(read).collect();
                for entry in &mut self.entries {
                    if let Some(new) = items.iter().find(|new| new["id"] == entry["id"]) {
                        *entry = new.clone();
                    }
                }
                if let Some(ids) = ids {
                    let all: Vec<_> = self.entries.iter().chain(&items).cloned().collect();
                    let find = |id: &String| all.iter().find(|one| one["id"] == **id).unwrap().clone();
                    self.entries = ids.iter().map(find).collect();
                }
                for more in texts {
                    let entry = self.entries.iter_mut().find(|entry| entry["id"] == *more.id).unwrap();
                    entry["content"]["text"] =
                        json!(entry["content"]["text"].as_str().unwrap().to_owned() + &more.text);
                }
            }
            Update::Refused(problem) => panic!("{problem}"),
        }
    }

    async fn until(&mut self, following: &Following, done: impl Fn(&[Value]) -> bool) {
        let wait = async {
            while !done(&self.entries) {
                self.apply(following.next().await.unwrap());
            }
        };
        assert!(timeout(Duration::from_secs(9), wait).await.is_ok(), "{:?}", self.entries);
    }
}

pub(crate) async fn open(folder: &Path, keys: &Arc<Memory>) -> Sdk {
    Sdk::open(folder.into(), "A phone".into(), Arc::clone(keys) as _).await.unwrap()
}

pub(crate) async fn post_json(hub: &Hub, path: &str, body: &Value) -> Value {
    let key = hub.send("POST".into(), path.into(), Some(body.to_string())).await.unwrap();
    serde_json::from_str(&hub.outcome(key).await.unwrap()).unwrap()
}

pub(crate) async fn state(hub: &Hub, wanted: HubState) {
    let wait = async {
        while hub.state() != wanted {
            hub.next_state(hub.state()).await.unwrap();
        }
    };
    assert!(timeout(Duration::from_secs(9), wait).await.is_ok(), "{:?}", hub.state());
}

fn says(entries: &[Value], text: &str) -> bool {
    entries.iter().any(|entry| entry["content"]["text"].as_str().is_some_and(|said| said.contains(text)))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_follows_a_chat_from_far_away_and_opens_it_offline() {
    let example = tokio::task::spawn_blocking(|| Program::start(&["--empty"])).await.unwrap();
    let (folder, keys) = (tempfile::tempdir().unwrap(), Arc::<Memory>::default());
    let sdk = open(folder.path(), &keys).await;
    let hub = sdk.pair(example.value("LINK")).await.unwrap();
    state(&hub, HubState::Connected { through_relay: true }).await;

    let new =
        json!({ "harness": "scripted", "machine": example.value("MACHINE"), "message": { "text": "burst" } });
    let agent = post_json(&hub, "/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    let path = format!("/v1/agents/{agent}/transcript");
    let (following, mut shown) = (hub.follow(path.clone(), vec![]), Shown::default());
    let client = example.client();
    let is_idle = async || client.get("/v1/agents").await.1[0]["activity"] == "idle";
    timeout(Duration::from_secs(9), async {
        while !is_idle().await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let expected = client.get(&path).await.1.as_array().unwrap().clone();
    assert!(expected.len() > 1, "{expected:?}");
    shown.until(&following, |entries| entries == expected).await;
    assert!(shown.updates < 200, "{}", shown.updates);

    let message = json!({ "text": "steps\ntell It is seen quickly." });
    post_json(&hub, &format!("/v1/agents/{agent}/messages"), &message).await;
    shown.until(&following, |entries| says(entries, "It is seen quickly.")).await;
    sdk.set_active(false);
    // The copy is written within a moment.
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop((following, hub, sdk));
    tokio::task::spawn_blocking(move || drop(example)).await.unwrap();

    let begun = Instant::now();
    let sdk = open(folder.path(), &keys).await;
    let (hub, mut shown) = (sdk.hubs().remove(0), Shown::default());
    let following = hub.follow(path, vec![]);
    shown.until(&following, |entries| says(entries, "It is seen quickly.")).await;
    assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
}

/// Passes on what the phone registers, and the messages for it.
async fn push_service() -> (String, mpsc::UnboundedReceiver<Bytes>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (sender, messages) = mpsc::unbounded_channel();
    let endpoint = format!("{url}/v1/push/one");
    let router = Router::new()
        .route("/v1/phones", post(async move || Json(json!({ "endpoint": endpoint }))))
        .route(
            "/v1/push/one",
            post(async |State(sender): State<mpsc::UnboundedSender<Bytes>>, message: Bytes| {
                sender.send(message).unwrap();
                axum::http::StatusCode::CREATED
            }),
        )
        .with_state(sender);
    tokio::spawn(axum::serve(listener, router).into_future());
    (url, messages)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_was_paired_at_home_works_elsewhere_too() {
    let example = tokio::task::spawn_blocking(|| Program::start(&["--empty"])).await.unwrap();
    let client = example.client();
    let code = client.post("/v1/pairing-codes", &json!({ "device": "client" })).await;
    let code = code["code"].as_str().unwrap().to_owned();
    // The way home, which ends when the phone leaves.
    let home = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (address, hub) = (home.local_addr().unwrap(), example.value("HUB").replace("http://", ""));
    let at_home = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        while let Ok((mut near, _)) = home.accept().await {
            let mut far = tokio::net::TcpStream::connect(&hub).await.unwrap();
            connections.spawn(async move { tokio::io::copy_bidirectional(&mut near, &mut far).await });
        }
    });
    let (folder, keys) = (tempfile::tempdir().unwrap(), Arc::<Memory>::default());
    let sdk = open(folder.path(), &keys).await;
    let hub = sdk.pair_at_home(format!("http://{address}"), code).await.unwrap();
    state(&hub, HubState::Connected { through_relay: false }).await;

    let (service, mut messages) = push_service().await;
    let phone = Phone {
        service,
        platform: "google".into(),
        app: "com.example.app".into(),
        token: "a token".into(),
        sandbox: false,
    };
    hub.register_phone(phone).await.unwrap();
    let device = client.get("/v1/notifications").await.1["devices"][0]["id"].as_str().unwrap().to_owned();
    client.post(&format!("/v1/notifications/devices/{device}/test"), &json!({})).await;
    let message = timeout(Duration::from_secs(9), messages.recv()).await.unwrap().unwrap();
    let opened = open_notification(&*keys, &BASE64_URL_SAFE_NO_PAD.encode(message)).unwrap();
    assert_eq!(opened.hub, hub.id());
    assert!(serde_json::from_str::<Value>(&opened.json).unwrap().is_object());

    // It learns where the relay is a moment after it has connected.
    tokio::time::sleep(Duration::from_millis(300)).await;
    at_home.abort();
    state(&hub, HubState::Connected { through_relay: true }).await;
    let list = hub.get("/v1/agents".into()).await.unwrap();
    assert!(list.contains("\"seq\""), "{list}");
    sdk.remove(hub.id()).await.unwrap();
    let left = client.get("/v1/clients").await.1.to_string();
    assert!(!left.contains("A phone"), "{left}");
    tokio::task::spawn_blocking(move || drop(example)).await.unwrap();
}

//! An app edits through the relay, with the real hub.

use std::{sync::Arc, time::Duration};

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_sdk::{Editing, Hub, HubState};
use loro::{LoroDoc, VersionVector};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    apps::{Memory, open, post_json, state},
    program::Program,
};

/// What the page in an app does.
struct Editor {
    editing: Editing,
    doc: LoroDoc,
    known: VersionVector,
    seat: Value,
}

fn bytes(text: &Value) -> Vec<u8> {
    BASE64_STANDARD.decode(text.as_str().unwrap()).unwrap()
}

impl Editor {
    async fn start(hub: &Hub, artifact: &str) -> Self {
        let editing = hub.edit(artifact);
        editing.hear(r#"{"type":"connect","query":{}}"#);
        let opened = hears(&editing, "open").await["data"].clone();
        let doc = LoroDoc::new();
        doc.import(&bytes(&opened["changes"])).unwrap();
        doc.set_peer_id(opened["editor"].as_str().unwrap().parse().unwrap()).unwrap();
        let seat = json!({ "document": opened["document"], "editor": opened["editor"] });
        Self { editing, known: VersionVector::decode(&bytes(&opened["known"])).unwrap(), doc, seat }
    }

    fn text(&self) -> String {
        self.doc.get_text("text").to_string()
    }

    /// The change, as a message to the hub has it.
    fn writes(&self, words: &str) -> Value {
        self.doc.get_text("text").insert(0, words).unwrap();
        self.doc.commit();
        let changes =
            self.doc.export_json_updates_without_peer_compression(&self.known, &self.doc.oplog_vv());
        let mut body = self.seat.clone();
        body["changes"] = serde_json::to_string(&changes.unwrap()).unwrap().into();
        body
    }

    fn says(&self, message: &Value) {
        self.editing.hear(&message.to_string());
    }
}

/// The next message of this kind.
async fn hears(editing: &Editing, kind: &str) -> Value {
    let wait = async {
        loop {
            let told: Value = serde_json::from_str(&editing.next().await.unwrap()).unwrap();
            if told["type"] == kind && told["data"]["type"] != "people" {
                return told;
            }
        }
    };
    timeout(Duration::from_secs(20), wait).await.unwrap_or_else(|_| panic!("no {kind} comes"))
}

/// Lets the scripted agent publish a document, and returns its ID.
async fn publish(hub: &Hub, machine: &str) -> String {
    let asked = "steps\nwrite trip.md Hello\nuse publish_artifact {\"files\":[\"trip.md\"],\"title\":\"Trip\",\"text\":\"Done.\"}";
    let new = json!({ "harness": "scripted", "machine": machine, "message": { "text": asked } });
    let agent = post_json(hub, "/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    let wait = async {
        loop {
            let list = hub.get(format!("/v1/artifacts?agent={agent}")).await.unwrap();
            let list: Value = serde_json::from_str(&list).unwrap();
            if let Some(id) = list["data"][0]["id"].as_str() {
                return id.to_owned();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(Duration::from_secs(20), wait).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_edits_from_far_away_and_loses_nothing_when_it_is_killed() {
    let example = tokio::task::spawn_blocking(|| Program::start(&["--empty"])).await.unwrap();
    let (folder, keys) = (tempfile::tempdir().unwrap(), Arc::<Memory>::default());
    let sdk = open(folder.path(), &keys).await;
    let hub = sdk.pair(example.value("LINK")).await.unwrap();
    state(&hub, HubState::Connected { through_relay: true }).await;
    let artifact = publish(&hub, &example.value("MACHINE")).await;

    let (mine, mut other) = (Editor::start(&hub, &artifact).await, Editor::start(&hub, &artifact).await);
    let body = mine.writes("Oh. ");
    mine.says(&json!({ "type": "send", "id": 5, "to": "changes", "body": body }));
    assert_eq!(hears(&mine.editing, "answer").await, json!({ "type": "answer", "id": 5, "code": null }));
    let news = hears(&other.editing, "news").await;
    other.doc.import(&bytes(&news["data"]["changes"])).unwrap();
    other.known = other.doc.oplog_vv();
    assert_eq!(other.text(), "Oh. Hello");

    // It is never sent, as without a network.
    let mut unsent = other.writes("Later. ");
    unsent["words"] = "Later. ".into();
    other.says(&json!({ "type": "keep", "unsent": unsent }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop((mine, other, hub, sdk));

    let sdk = open(folder.path(), &keys).await;
    let hub = sdk.hubs().remove(0);
    let wait = async {
        while !hub.unsent_edits().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    assert!(timeout(Duration::from_secs(20), wait).await.is_ok(), "{:?}", hub.unsent_edits());
    assert_eq!(Editor::start(&hub, &artifact).await.text(), "Later. Oh. Hello");
    drop((hub, sdk));
    tokio::task::spawn_blocking(move || drop(example)).await.unwrap();
}

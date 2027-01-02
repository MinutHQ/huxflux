use std::{sync::Arc, time::Duration};

use huxflux_sdk::{Editing, Hub, HubState, Sdk};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::support::{Gate, Memory, Network, ScriptedHub, app, keys, quick, until};

async fn next(editing: &Editing) -> Value {
    let told = timeout(Duration::from_secs(8), editing.next()).await.unwrap().unwrap();
    serde_json::from_str(&told).unwrap()
}

/// Waits for the next one that isn't about people.
async fn told(editing: &Editing, kind: &str) -> Value {
    loop {
        let told = next(editing).await;
        if told["type"] != "news" {
            assert_eq!(told["type"], kind, "{told}");
            return told;
        }
    }
}

fn say(editing: &Editing, message: &Value) {
    editing.hear(&message.to_string());
}

fn connect(editing: &Editing) {
    say(editing, &json!({ "type": "connect", "query": {} }));
}

fn send(editing: &Editing, editor: &str, changes: &str) {
    let body = json!({ "document": "doc", "editor": editor, "changes": changes });
    say(editing, &json!({ "type": "send", "id": 1, "to": "changes", "body": body }));
}

fn keep(editing: &Editing, editor: &str, changes: &str) {
    let unsent = json!({ "document": "doc", "editor": editor, "changes": changes, "words": "so" });
    say(editing, &json!({ "type": "keep", "unsent": unsent }));
}

fn arrived(hub: &ScriptedHub) -> Vec<(String, String)> {
    hub.now().document.changes.clone()
}

fn one(editor: &str, changes: &str) -> Vec<(String, String)> {
    vec![(editor.into(), changes.into())]
}

async fn start_again(folder: &tempfile::TempDir, keys: &Arc<Memory>) -> (Sdk, Hub) {
    let keys = Arc::clone(keys) as _;
    let sdk = Sdk::open_with(folder.path().into(), "phone".into(), keys, quick()).await.unwrap();
    let hub = sdk.hubs().remove(0);
    (sdk, hub)
}

#[tokio::test]
async fn an_editor_connects_again_after_each_loss() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    gate.becomes(Network::Away);
    let (sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    let editing = this.edit("a");
    connect(&editing);
    say(&editing, &json!({ "type": "state", "unsent": false }));
    editing.hear("{");
    editing.hear(r#"{"type":"send","id":1,"to":"../../agents","body":{}}"#);
    assert!(timeout(Duration::from_millis(200), editing.next()).await.is_err(), "the editor needn't know");
    gate.becomes(Network::Fine);
    let open = told(&editing, "open").await;
    assert_eq!(open["data"], json!({ "document": "doc", "editor": "1", "text": "größer", "version": 3 }));
    assert_eq!(next(&editing).await, json!({ "type": "news", "data": { "type": "people" } }));

    send(&editing, "1", "a");
    assert_eq!(told(&editing, "answer").await, json!({ "type": "answer", "id": 1, "code": null }));
    let losses: [&dyn Fn(); 4] =
        [&|| gate.cut(), &|| gate.becomes(Network::Silent), &|| sdk.network_changed(), &|| {
            hub.now().document.end_streams();
        }];
    for lose in losses {
        lose();
        assert_eq!(told(&editing, "offline").await["code"], "no_connection");
        gate.becomes(Network::Fine);
        let query = json!({ "document": "doc", "editor": "1", "has": "a+/=" });
        say(&editing, &json!({ "type": "connect", "query": query }));
        assert_eq!(told(&editing, "open").await["data"]["editor"], "1");
        assert_eq!(hub.now().document.opened.last().unwrap()["has"], "a+/=");
    }
    until("only one stream is open", || hub.now().document.connected == ["1"]).await;
    drop(editing);
    until("it leaves", || hub.now().document.connected.is_empty()).await;
    assert_eq!(arrived(&hub), one("1", "a"));
}

#[tokio::test]
async fn the_editor_hears_why_something_was_refused() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    let (_sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    let editing = this.edit("a");
    connect(&editing);
    told(&editing, "open").await;
    let codes = [
        ((400, "broken_change"), "broken_change"),
        ((409, "not_open"), "not_open"),
        ((429, "slow_down"), "too_fast"),
        ((502, "bad_gateway"), "internal"),
    ];
    for (refusal, code) in codes {
        hub.now().document.refusal = Some(refusal);
        send(&editing, "1", "a");
        assert_eq!(told(&editing, "answer").await["code"], code);
    }
    gate.becomes(Network::Away);
    told(&editing, "offline").await;
    send(&editing, "1", "a");
    assert_eq!(told(&editing, "answer").await["code"], "no_connection");
    hub.now().document.is_gone = true;
    connect(&editing);
    gate.becomes(Network::Fine);
    assert_eq!(told(&editing, "offline").await["code"], "artifact_not_found");
    assert_eq!(arrived(&hub), []);
}

#[tokio::test]
async fn a_page_gets_its_own_pictures_and_no_scripts() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let editing = this.edit("a");
    connect(&editing);
    told(&editing, "open").await;
    for (path, url) in [
        ("./a.png?1", Some("data:image/png;base64,YWJj")),
        ("a.js", None),
        ("big.png", None),
        ("../a.png", None),
        ("http://elsewhere/a.png", None),
    ] {
        say(&editing, &json!({ "type": "load", "path": path }));
        let expected = json!({ "type": "loaded", "path": path, "url": url });
        assert_eq!(told(&editing, "loaded").await, expected);
    }
}

#[tokio::test]
async fn what_was_written_offline_arrives_after_the_app_was_killed() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let gate = Gate::to(hub.address).await;
    let (sdk, this) = app(folder.path(), &keys, &gate.url()).await;
    let editing = this.edit("a");
    connect(&editing);
    told(&editing, "open").await;
    gate.becomes(Network::Away);
    told(&editing, "offline").await;
    keep(&editing, "1", "first");
    keep(&editing, "1", "first and second");
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop((editing, this, sdk));

    let (sdk, this) = start_again(&folder, &keys).await;
    let [edit] = &*this.unsent_edits() else { panic!("{:?}", this.unsent_edits()) };
    assert_eq!((&*edit.artifact, &*edit.words, &edit.problem), ("a", "so", &None));
    let files = std::fs::read_dir(folder.path().join("hubs").join(this.id()).join("edits")).unwrap();
    for file in files {
        let saved = std::fs::read(file.unwrap().path()).unwrap();
        assert!(!saved.windows(5).any(|part| part == b"first"), "it is encrypted");
    }
    // The next editor begins with it.
    hub.now().document.refusal = Some((502, "bad_gateway"));
    let editing = this.edit("a");
    connect(&editing);
    gate.becomes(Network::Fine);
    assert_eq!(told(&editing, "open").await["data"]["editor"], "2");
    until("it arrives", || arrived(&hub) == one("1", "first and second")).await;
    until("it is forgotten", || this.unsent_edits().is_empty()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop((editing, this, sdk));
    let (_sdk, this) = start_again(&folder, &keys).await;
    assert_eq!(this.unsent_edits(), []);
}

#[tokio::test]
async fn an_open_editor_sends_its_changes_by_itself() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (editing, other) = (this.edit("a"), this.edit("a"));
    connect(&editing);
    told(&editing, "open").await;
    keep(&editing, "1", "mine");
    connect(&other);
    told(&other, "open").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(arrived(&hub), []);
    say(&editing, &json!({ "type": "keep", "unsent": null }));
    assert_eq!(this.unsent_edits(), []);

    keep(&editing, "1", "more");
    drop(editing);
    // Without any editor.
    until("it arrives", || arrived(&hub) == one("1", "more")).await;
    until("it is forgotten", || this.unsent_edits().is_empty()).await;
    until("it leaves", || hub.now().document.connected == ["2"]).await;
}

#[tokio::test]
async fn what_cannot_be_sent_stays_until_the_app_forgets_it() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let (sdk, this) = app(folder.path(), &keys, &hub.url()).await;
    let lose = async |change: fn(&ScriptedHub), code: &str| {
        let editing = this.edit("a");
        connect(&editing);
        let editor = told(&editing, "open").await["data"]["editor"].as_str().unwrap().to_owned();
        keep(&editing, &editor, "late");
        change(&hub);
        drop(editing);
        let has =
            || this.unsent_edits().iter().any(|edit| edit.problem.as_ref().is_some_and(|p| p.code == code));
        until(code, has).await;
    };
    lose(|hub| hub.now().document.refusal = Some((400, "broken_change")), "broken_change").await;
    lose(|hub| hub.now().document.id = "another", "document_began_again").await;
    assert_eq!(arrived(&hub), []);
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop((this, sdk));

    let (_sdk, this) = start_again(&folder, &keys).await;
    until("it is connected", || matches!(this.state(), HubState::Connected { .. })).await;
    let edits = this.unsent_edits();
    assert_eq!(edits.iter().map(|edit| &*edit.words).collect::<Vec<_>>(), ["so", "so"]);
    for edit in edits {
        this.forget_edit(edit.key).await.unwrap();
    }
    assert_eq!(this.unsent_edits(), []);
}

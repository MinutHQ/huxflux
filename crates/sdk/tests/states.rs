use std::sync::Arc;

use huxflux_computer::Computer;
use huxflux_sdk::{HubState, Keys, Problem, Result, Sdk};
use serde_json::json;

use crate::support::{ScriptedHub, app, keys, quick, until};

#[tokio::test]
async fn the_app_knows_the_machine_that_it_runs_on() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (sdk, _this) = app(folder.path(), &keys(), &hub.url()).await;
    if let Some(computer) = Computer::this() {
        assert!(sdk.is_this_computer(computer.mark("any salt")).await);
    }
    assert!(!sdk.is_this_computer("salt:hash".into()).await, "another one");
}

#[tokio::test]
async fn the_app_learns_what_the_user_has_to_do() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let known = this.next_state(HubState::Connecting { problem: None }).await.unwrap();
    assert_eq!(known, HubState::Connected { through_relay: false });
    for (status, code, expected) in
        [(426, "whatever", HubState::AppTooOld), (401, "invalid_token", HubState::NotPaired)]
    {
        hub.now().refusal = Some((status, code));
        // It finds out with the next request.
        this.get("/v1/list".into()).await.unwrap_err();
        until("the state changes", || this.state() == expected).await;
        let problem = this.get("/v1/list".into()).await.unwrap_err();
        assert!(["app_too_old", "not_paired"].contains(&&*problem.code), "{problem}");
        let key = this.send("POST".into(), "/v1/do/it".into(), None).await.unwrap();
        hub.now().refusal = None;
        sdk.network_changed();
        assert!(this.outcome(key).await.is_ok(), "it is sent once the user has done that");
    }
}

#[tokio::test]
async fn nobody_at_home_is_no_reason_to_wait_forever() {
    let folder = tempfile::tempdir().unwrap();
    let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    let (_sdk, this) = app(folder.path(), &keys(), &format!("http://{free}")).await;
    assert_eq!(this.get("/v1/list".into()).await.unwrap_err().code, "hub_unavailable");
    assert!(matches!(this.state(), HubState::Connecting { .. }));
}

#[tokio::test]
async fn only_one_app_uses_a_folder() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let (sdk, this) = app(folder.path(), &keys, &hub.url()).await;
    let open = || Sdk::open_with(folder.path().into(), "phone".into(), Arc::clone(&keys) as _, quick());
    assert_eq!(open().await.err().unwrap().code, "already_open");
    drop((sdk, this));
    assert_eq!(open().await.unwrap().hubs().len(), 1);
}

#[tokio::test]
async fn after_its_end_another_can_begin_although_the_app_still_has_parts_of_it() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let (sdk, this) = app(folder.path(), &keys, &hub.url()).await;
    let (editing, following) = (this.edit("art_1"), this.follow("/v1/list".into(), Vec::new()));
    let unsent = json!({ "document": "doc_1", "editor": "1", "changes": "{}", "words": "Hi" });
    editing.hear(&json!({ "type": "keep", "unsent": unsent }).to_string());
    sdk.end().await;
    sdk.end().await;
    let again = Sdk::open_with(folder.path().into(), "phone".into(), Arc::clone(&keys) as _, quick());
    let again = again.await.unwrap();
    assert_eq!(again.hubs().len(), 1);
    assert_eq!(this.get("/v1/list".into()).await.unwrap_err().code, "closed");
    assert!(again.hubs()[0].get("/v1/list".into()).await.is_ok(), "the new one works");
    assert_eq!(again.hubs()[0].unsent_edits().len(), 1, "what was written last is saved");
    let refused = sdk.add_with_token(hub.url(), "token".into()).await.err().unwrap();
    assert_eq!(refused.code, "closed");
    drop((editing, following));
}

const HELD: &str = "HUXFLUX_TEST_HOLDS";

/// Another process, for the test below. It does nothing otherwise.
#[tokio::test]
async fn holds_a_folder_until_it_is_killed() {
    let Some(folder) = std::env::var_os(HELD).map(std::path::PathBuf::from) else { return };
    let _sdk = Sdk::open_with(folder.clone(), "phone".into(), keys() as _, quick()).await.unwrap();
    tokio::fs::write(folder.join("held"), "").await.unwrap();
    std::future::pending::<()>().await;
}

#[tokio::test]
async fn an_app_that_crashed_can_start_again_at_once() {
    let folder = tempfile::tempdir().unwrap();
    let open = || Sdk::open_with(folder.path().into(), "phone".into(), keys() as _, quick());
    let mut other = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "states::holds_a_folder_until_it_is_killed"])
        .env(HELD, folder.path())
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    until("the other one has it", || folder.path().join("held").exists()).await;
    assert_eq!(open().await.err().unwrap().code, "already_open");
    other.kill().await.unwrap();
    open().await.unwrap();
}

#[tokio::test]
async fn an_address_without_protection_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let sdk = Sdk::open_with(folder.path().into(), "phone".into(), keys() as _, quick()).await.unwrap();
    for (address, code) in [
        ("http://192.168.1.5:4700", "not_protected"),
        ("ftp://hub.example", "invalid_address"),
        ("hub", "invalid_address"),
        ("", "invalid_address"),
    ] {
        let refused = sdk.pair_at_home(address.into(), "code".into()).await.err().unwrap();
        assert_eq!(refused.code, code, "{address}");
    }
    assert!(sdk.pair("huxflux://pair?nonsense".into()).await.is_err());
    assert!(sdk.hubs().is_empty());
}

/// A mistake in the app's own code must not end the app.
struct Broken;

impl Keys for Broken {
    fn read(&self) -> Result<Option<Vec<u8>>> {
        panic!("a mistake in the app")
    }

    fn save(&self, _: Vec<u8>) -> Result<()> {
        Err(Problem::new("locked", "The keychain is locked."))
    }
}

/// Otherwise the app would think that it was never paired.
struct Locked;

impl Keys for Locked {
    fn read(&self) -> Result<Option<Vec<u8>>> {
        Err(Problem::new("locked", "The keychain is locked."))
    }

    fn save(&self, _: Vec<u8>) -> Result<()> {
        panic!("nothing may replace what can't be read")
    }
}

#[tokio::test]
async fn a_keychain_that_does_not_work_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let open = |keys: Arc<dyn Keys>| Sdk::open_with(folder.path().into(), "phone".into(), keys, quick());
    assert_eq!(open(Arc::new(Broken)).await.err().unwrap().code, "internal");
    assert_eq!(open(Arc::new(Locked)).await.err().unwrap().code, "locked");
}

use std::sync::Arc;

use huxflux_sdk::{HubState, Keys, Problem, Result, Sdk};

use crate::support::{ScriptedHub, app, keys, quick, until};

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

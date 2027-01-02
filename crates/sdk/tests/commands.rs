use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use huxflux_sdk::{Hub, Sdk, Timing};

use crate::support::{Gate, Network, ScriptedHub, app, keys, quick, until};

async fn send(hub: &Hub, what: &str) -> String {
    hub.send("POST".into(), format!("/v1/do/{what}"), Some("{}".into())).await.unwrap()
}

#[tokio::test]
async fn a_command_is_carried_out_once_when_its_answer_is_lost() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    let (_sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    hub.now().lost_answers = 2;
    let first = send(&this, "first").await;
    assert_eq!(this.outcome(first.clone()).await.unwrap(), r#"{"did":"first"}"#);
    assert_eq!(hub.now().tried, 3);
    assert_eq!(this.outcome(first.clone()).await.unwrap(), r#"{"did":"first"}"#, "also when asked again");

    gate.becomes(Network::Silent);
    let second = send(&this, "second").await;
    until("it notices", || !matches!(this.state(), huxflux_sdk::HubState::Connected { .. })).await;
    assert_eq!(this.commands().len(), 1);
    gate.becomes(Network::Fine);
    this.outcome(second.clone()).await.unwrap();
    let done: Vec<_> = hub.now().done.iter().map(|(key, _)| key.clone()).collect();
    assert_eq!(done, [first, second]);
    assert_eq!(this.commands(), []);
}

#[tokio::test]
async fn commands_go_on_after_the_app_was_killed() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let (sdk, this) = app(folder.path(), &keys, &hub.url()).await;
    hub.now().stuck = Some("slow".into());
    let (slow, next) = (send(&this, "slow").await, send(&this, "slow").await);
    until("it arrives", || hub.now().tried == 1).await;
    drop((sdk, this));
    hub.now().stuck = None;

    let sdk = Sdk::open_with(folder.path().into(), "phone".into(), keys as _, quick()).await.unwrap();
    let this = sdk.hubs().remove(0);
    assert!(this.outcome(slow.clone()).await.is_ok() && this.outcome(next.clone()).await.is_ok());
    let done: Vec<_> = hub.now().done.iter().map(|(key, _)| key.clone()).collect();
    assert_eq!(done, [slow, next], "each once, and in order");
}

#[tokio::test]
async fn a_command_that_waits_holds_up_only_those_about_the_same() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    hub.now().stuck = Some("slow".into());
    let _first = send(&this, "slow").await;
    until("it arrives", || hub.now().tried == 1).await;
    let second = send(&this, "slow").await;
    let other = send(&this, "other").await;
    assert!(this.outcome(other).await.is_ok());
    assert_eq!(hub.now().tried, 2);
    this.forget(second.clone()).await.unwrap();
    assert_eq!(this.outcome(second).await.unwrap_err().code, "command_not_found");
}

#[tokio::test]
async fn a_refused_command_stays_until_the_app_forgets_it() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let (sdk, this) = app(folder.path(), &keys, &hub.url()).await;
    let key = send(&this, "refused").await;
    assert_eq!(this.outcome(key.clone()).await.unwrap_err().code, "not_now");
    until("it is saved", || this.commands()[0].problem.is_some()).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop((sdk, this));
    let sdk = Sdk::open_with(folder.path().into(), "phone".into(), keys as _, quick()).await.unwrap();
    let this = sdk.hubs().remove(0);
    assert_eq!(this.outcome(key.clone()).await.unwrap_err().code, "not_now");
    assert_eq!((hub.now().tried, this.commands().len()), (1, 1));
    this.forget(key).await.unwrap();
    assert_eq!(this.commands(), []);
}

/// The hub has forgotten by then that it knows the command.
#[tokio::test]
async fn an_old_command_is_not_sent_again() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let timing = Timing { remembered: Duration::ZERO, ..quick() };
    let sdk = Sdk::open_with(folder.path().into(), "phone".into(), Arc::clone(&keys) as _, timing);
    let sdk = sdk.await.unwrap();
    let this = sdk.add_with_token(hub.url(), "secret".into()).await.unwrap();
    hub.now().lost_answers = 1;
    let key = send(&this, "it").await;
    assert_eq!(this.outcome(key).await.unwrap_err().code, "outcome_unknown");
    assert_eq!(hub.now().tried, 1);
}

#[tokio::test]
async fn a_secret_is_sent_now_or_never_and_is_nowhere_on_the_device() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    let (_sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    let give = async |what: &str| {
        this.send_unsaved("POST".into(), format!("/v1/do/{what}"), Some("{}".into())).await
    };
    let before = files(folder.path());

    hub.now().lost_answers = 2;
    assert_eq!(give("first").await.unwrap(), r#"{"did":"first"}"#);
    assert_eq!(hub.now().tried, 3);
    assert_eq!(hub.now().done.len(), 1, "with the same key");
    assert_eq!(give("refused").await.unwrap_err().code, "not_now");
    hub.now().lost_answers = 100;
    assert_eq!(give("second").await.unwrap_err().code, "outcome_unknown");
    hub.now().lost_answers = 0;
    assert_eq!((this.commands(), files(folder.path())), (vec![], before.clone()));

    gate.becomes(Network::Silent);
    until("it notices", || !matches!(this.state(), huxflux_sdk::HubState::Connected { .. })).await;
    let tried = hub.now().tried;
    let offline = give("third").await.unwrap_err().code;
    assert!(["hub_unavailable", "hub_too_slow"].contains(&&*offline), "{offline}");
    gate.becomes(Network::Fine);
    until("it is back", || matches!(this.state(), huxflux_sdk::HubState::Connected { .. })).await;
    send(&this, "other").await;
    until("the other one arrives", || hub.now().tried > tried).await;
    assert!(hub.now().done.iter().all(|(_, what)| what != "third"));
    assert_ne!(files(folder.path()), before, "others are saved");
}

fn files(folder: &Path) -> BTreeSet<PathBuf> {
    let all = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    all.flat_map(|path| if path.is_dir() { files(&path) } else { BTreeSet::from([path]) }).collect()
}

#[tokio::test]
async fn something_else_than_a_command_is_refused() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    for (method, path) in [("PO ST", "/v1/do/it"), ("POST", "http://elsewhere.example/v1/"), ("POST", "")] {
        let sent = this.send(method.into(), path.into(), None).await;
        assert_eq!(sent.unwrap_err().code, "invalid_request");
        let sent = this.send_unsaved(method.into(), path.into(), None).await;
        assert_eq!(sent.unwrap_err().code, "invalid_request");
    }
    let odd = this.send("POST".into(), "/v1/do/\n".into(), None).await.unwrap();
    assert!(this.outcome(odd).await.is_err());
}

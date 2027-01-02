use crate::support::{Running, about, id, nothing};
use huxflux_plugins::{PluginChange, change_plugin};
use huxflux_policy::Caller;
use serde_json::json;

async fn turn(running: &Running, on: bool) {
    let change = PluginChange { on: Some(on), ..PluginChange::default() };
    running.hub.write(move |tx| change_plugin(tx, Caller::User, &id("acme.a"), &change)).await.unwrap();
    running.plugins.follow().await.unwrap();
}

#[tokio::test]
async fn the_user_sees_whether_it_runs() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_echo"], "")).await;
    running.until("acme.a", |plugin| plugin.is_running && plugin.problem.is_none()).await;
    assert_eq!(running.call("acme.a", "a_echo", json!({ "x": 1 })).await.unwrap(), r#"{"x": 1}"#);

    turn(&running, false).await;
    running.until("acme.a", |plugin| !plugin.is_running).await;
    assert!(running.call("acme.a", "a_echo", nothing()).await.unwrap_err().starts_with("Not done"));
    turn(&running, true).await;
    running.until("acme.a", |plugin| plugin.is_running).await;
    assert!(running.call("acme.a", "a_echo", nothing()).await.is_ok());
}

#[tokio::test]
async fn an_update_replaces_the_program_that_runs() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_where"], "")).await;
    let before = running.call("acme.a", "a_where", nothing()).await;
    let folder = running.folder("a", &about("a", "", &["a_where"], "").replace("\"1\"", "\"2\""));
    let copy = running.add(&folder).await;
    let is_new = |text: &str| text.contains(&copy);
    running.plugins.follow().await.unwrap();
    let after = running.call("acme.a", "a_where", nothing()).await;
    assert!(!before.is_ok_and(|text| is_new(&text)) && is_new(&after.unwrap()));
}

#[tokio::test]
async fn one_that_crashes_starts_again_and_one_that_never_works_is_turned_off() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_crash"], "")).await;
    running.until("acme.a", |plugin| plugin.is_running).await;
    let lost = running.call("acme.a", "a_crash", nothing()).await.unwrap_err();
    assert!(lost.contains("isn't known"), "{lost}");
    let failed = running.until("acme.a", |plugin| plugin.problem.is_some()).await.problem.unwrap();
    assert!(failed.contains("something broke") && failed.contains('3'), "{failed}");
    running.until("acme.a", |plugin| plugin.is_running).await;
}

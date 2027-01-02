use std::{fs, time::Duration};

use crate::support::{Running, about, id, nothing, shown};
use huxflux_plugins::Fault;
use serde_json::{Value, json};
use tokio::{process::Command, time::Instant};

#[tokio::test]
async fn one_that_lies_about_its_name_never_runs() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_echo"], "liar")).await;
    let off = running.until("acme.a", |plugin| !plugin.is_on).await;
    assert_eq!(off.problem.unwrap(), "It says that it is \"acme.other\", not acme.a.");
    assert!(!off.is_running);
}

#[tokio::test]
async fn one_that_never_starts_is_turned_off_with_what_it_wrote() {
    let running = Running::start();
    let mut failures = running.plugins.failures();
    running.install("a", &about("a", "", &["a_echo"], "crash")).await;
    let off = running.until("acme.a", |plugin| !plugin.is_on).await;
    assert!(off.problem.unwrap().contains("no such library"));
    let failure = failures.recv().await.unwrap();
    assert_eq!(failure.plugin.as_str(), "acme.a");
    assert!(failure.problem.contains("no such library"));
    assert!(running.call("acme.a", "a_echo", nothing()).await.unwrap_err().starts_with("Not done"));
}

#[tokio::test]
async fn one_that_floods_its_output_is_stopped() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_flood"], "")).await;
    assert!(running.call("acme.a", "a_flood", nothing()).await.unwrap_err().contains("isn't known"));
    let failed = running.until("acme.a", |plugin| plugin.problem.is_some()).await;
    assert!(failed.problem.unwrap().contains("too much at once"));
}

#[tokio::test]
async fn one_can_not_answer_for_another() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_others"], "")).await;
    running.install("b", &about("b", "", &["b_x"], "").replace("b_x", "b_wait")).await;
    // The program knows only names with a_, so this one goes straight to it.
    let (slow, mine) = tokio::join!(
        running.call("acme.b", "a_wait", nothing()),
        running.call("acme.a", "a_others", nothing())
    );
    assert_eq!((slow.unwrap(), mine.unwrap()), ("waited".into(), "mine".into()));
}

#[tokio::test]
async fn answers_that_are_wrong_or_too_long_are_dealt_with() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_long", "a_wrong", "a_refuse"], "")).await;
    // It can answer before the hub has saved that it runs.
    running.until("acme.a", |plugin| plugin.is_running).await;
    let long = running.call("acme.a", "a_long", nothing()).await.unwrap();
    assert!(long.chars().count() < 41_000 && long.ends_with("[The rest was left out.]"));
    assert!(running.call("acme.a", "a_wrong", nothing()).await.unwrap_err().contains("no text"));
    assert_eq!(running.call("acme.a", "a_refuse", nothing()).await.unwrap_err(), "Not today.");
    assert!(shown(&running.hub, "acme.a").await.is_running);
}

async fn process(running: &Running) -> String {
    let text = running.call("acme.a", "a_where", nothing()).await.unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["process"].to_string()
}

#[tokio::test]
async fn one_that_is_killed_in_the_middle_starts_again() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_hang", "a_where"], "")).await;
    let first = process(&running).await;
    let kill = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(Command::new("kill").args(["-KILL", &first]).status().await.unwrap().success());
    };
    let (answer, ()) = tokio::join!(running.call("acme.a", "a_hang", nothing()), kill);
    assert!(answer.unwrap_err().contains("isn't known"));
    running.until("acme.a", |plugin| plugin.problem.is_some()).await;
    assert_ne!(process(&running).await, first);
}

#[tokio::test]
async fn one_that_hangs_is_started_again() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_hang", "a_where"], "")).await;
    let first = process(&running).await;
    let plugin = id("acme.a");
    let call = json!({ "name": "a_hang", "arguments": {} });
    for _ in 0..3 {
        let ask = running.plugins.request(&plugin, "tools/call", call.clone(), Duration::from_millis(50));
        assert_eq!(ask.await, Err(Fault::Lost));
    }
    running.until("acme.a", |plugin| plugin.problem.is_some()).await;
    assert_ne!(process(&running).await, first);
}

#[tokio::test]
async fn one_that_does_not_stop_is_killed() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_echo"], "stubborn")).await;
    running.until("acme.a", |plugin| plugin.is_running).await;
    let began = Instant::now();
    running.folder("a", &about("a", "", &["a_echo"], ""));
    running.add(&running.place.path().join("a")).await;
    running.plugins.follow().await.unwrap();
    assert!(running.call("acme.a", "a_echo", nothing()).await.is_ok());
    assert!(began.elapsed() < Duration::from_secs(20));
}

#[tokio::test]
async fn it_sees_nothing_of_the_hubs_environment_and_has_its_own_folders() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_where"], "")).await;
    running.until("acme.a", |plugin| plugin.is_running).await;
    let text = running.call("acme.a", "a_where", nothing()).await.unwrap();
    assert!(text.contains("/hub/plugins/copies/") && !text.contains("CARGO"), "{text}");
}

#[tokio::test]
async fn what_changes_in_the_original_does_not_run() {
    let running = Running::start();
    let folder = running.folder("a", &about("a", "", &["a_echo"], ""));
    let copy = running.add(&folder).await;
    fs::write(folder.join("plugin.py"), "raise SystemExit('changed')").unwrap();
    crate::support::approve(&running.hub, "acme.a", &copy).await.unwrap();
    running.until("acme.a", |plugin| plugin.is_running).await;
}

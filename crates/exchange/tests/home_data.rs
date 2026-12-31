use std::time::{Duration, Instant};

use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{home, ok, refused};

#[tokio::test]
async fn a_page_saves_what_people_and_agents_enter() {
    let home = home().await;
    let made = home.push("1", json!({ "tasks": { "change": "all" }, "votes": { "see": "own" } })).await;
    let path = format!("/artifacts/{}/data/tasks", made["id"].as_str().unwrap());
    let add = |value: &str| {
        let content = json!({ "value": value });
        home.ask(Method::POST, &path).header("idempotency-key", value).json(&content)
    };
    let list = home.get(&path).await;
    let first = ok(add("one")).await;
    assert_eq!(ok(add("one")).await, first);
    let without = home.ask(Method::POST, &path).json(&json!({ "value": 1 }));
    assert_eq!(refused(without).await, (400, "invalid".into()));
    let one = format!("{path}/{}", first["id"].as_str().unwrap());
    let change = |rev: u32| {
        home.agent(Method::PUT, &one).header("if-match", rev.to_string()).json(&json!({ "value": "done" }))
    };
    assert_eq!(ok(change(1)).await["changedBy"]["agent"]["name"], "Report");
    assert_eq!(refused(change(1)).await, (409, "conflict".into()));
    ok(home.ask(Method::DELETE, &one)).await;
    let after = list["after"].as_str().unwrap();
    let news = home.get(&format!("{path}/changes?after={after}")).await;
    assert_eq!(news["removed"], json!([first["id"]]));
    assert_eq!(refused(home.ask(Method::GET, &format!("{path}/changes?after=99"))).await.0, 410);
    let other = path.replace("tasks", "other");
    assert_eq!(refused(home.ask(Method::GET, &other)).await, (404, "not_found".into()));

    let votes = path.replace("tasks", "votes");
    let vote = home.ask(Method::POST, &votes).header("idempotency-key", "a").json(&json!({ "value": 1 }));
    ok(vote).await;
    assert_eq!(home.get(&votes).await["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn whoever_waits_hears_of_a_change_at_once() {
    let home = home().await;
    let made = home.push("1", json!({ "tasks": {} })).await;
    let path = format!("/artifacts/{}/data/tasks", made["id"].as_str().unwrap());
    let after = home.get(&path).await["after"].as_str().unwrap().to_owned();
    let start = Instant::now();
    let changes = format!("{path}/changes?after={after}&wait=50");
    let waits = home.get(&changes);
    let add = async {
        tokio::task::yield_now().await;
        ok(home.ask(Method::POST, &path).header("idempotency-key", "a").json(&json!({ "value": 1 }))).await
    };
    let (news, added) = tokio::join!(waits, add);
    assert_eq!(news["changed"][0]["id"], added["id"]);
    assert!(start.elapsed() < Duration::from_secs(20));
    let none = home.get(&format!("{path}/changes?after={}", news["after"].as_str().unwrap())).await;
    assert_eq!((&none["changed"], &none["after"]), (&json!([]), &news["after"]));
}

#[tokio::test]
async fn people_and_agents_talk_about_it() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}/comments", made["id"].as_str().unwrap());
    let content =
        json!({ "version": made["current"], "text": "Good", "place": { "type": "quote", "text": "1" } });
    let send = || home.agent(Method::POST, &path).header("idempotency-key", "a").json(&content);
    let first = ok(send()).await;
    assert_eq!(ok(send()).await["id"], first["id"]);
    assert_eq!(first["by"]["agent"]["system"], "Laptop");
    assert!(first["by"]["person"]["name"].is_string());
    let one = format!("{path}/{}", first["id"].as_str().unwrap());
    let changed = ok(home.ask(Method::PATCH, &one).json(&json!({ "resolved": true }))).await;
    assert_eq!((&changed["resolved"], &changed["place"]["text"]), (&json!(true), &json!("1")));
    let wrong = json!({ "version": "a".repeat(64), "text": "a" });
    let wrong = home.ask(Method::POST, &path).header("idempotency-key", "b").json(&wrong);
    assert_eq!(refused(wrong).await, (404, "not_found".into()));
    ok(home.ask(Method::DELETE, &one)).await;
    assert_eq!(home.get(&path).await["items"], json!([]));
}

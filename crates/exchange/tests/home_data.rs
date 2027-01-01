//! What pages save at this hub, for other systems.

use std::time::{Duration, Instant};

use huxflux_access::KeyReach;
use huxflux_commonartifacts::{Right, Rights};
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};

use crate::support::{Home, created, home, key, next_there, ok, refused};

fn add(home: &Home, path: &str, key: &str, value: &Value) -> RequestBuilder {
    home.ask(Method::POST, path).header("idempotency-key", key).json(&json!({ "value": value }))
}

/// The path of this collection in a new artifact.
async fn collection(home: &Home, name: &str, data: Value) -> String {
    let made = home.push("1", data).await;
    format!("/artifacts/{}/data/{name}", made["id"].as_str().unwrap())
}

#[tokio::test]
async fn a_page_saves_what_people_and_agents_enter() {
    let home = home().await;
    let path = collection(&home, "tasks", json!({ "tasks": { "change": "all" } })).await;
    let list = home.get(&path).await;
    let first = created(add(&home, &path, "a", &json!("one"))).await;
    let again = add(&home, &path, "a", &json!("one")).send().await.unwrap();
    assert_eq!(again.status().as_u16(), 200);
    assert_eq!(again.json::<Value>().await.unwrap(), first);
    assert_eq!(refused(add(&home, &path, "a", &json!("two"))).await, (400, "invalid".into()));
    let without = home.ask(Method::POST, &path).json(&json!({ "value": 1 }));
    assert_eq!(refused(without).await, (400, "invalid".into()));
    let empty = home.ask(Method::POST, &path).header("idempotency-key", "b").json(&json!({}));
    assert_eq!(refused(empty).await, (400, "invalid".into()));

    let one = format!("{path}/{}", first["id"].as_str().unwrap());
    let change = |rev: &str| {
        home.agent(Method::PUT, &one).header("if-match", rev).json(&json!({ "value": { "done": true } }))
    };
    assert_eq!(ok(change("\"1\"")).await["changedBy"]["agent"]["name"], "Report");
    assert_eq!(refused(change("\"1\"")).await, (409, "conflict".into()));
    assert_eq!(ok(change("W/\"2\"")).await["rev"], 3);
    assert_eq!(refused(change("new")).await, (400, "invalid".into()));
    let without = home.ask(Method::PUT, &one).json(&json!({ "value": 1 }));
    assert_eq!(refused(without).await, (400, "invalid".into()));
    ok(home.ask(Method::DELETE, &one)).await;
    let news = home.get(&format!("{path}/changes?after={}", list["after"].as_str().unwrap())).await;
    assert_eq!((&news["removed"], &news["changed"]), (&json!([first["id"]]), &json!([])));
    let ahead = home.ask(Method::GET, &format!("{path}/changes?after=99"));
    assert_eq!(refused(ahead).await, (410, "gone".into()));
    let wrong = home.ask(Method::GET, &format!("{path}/changes?after=x"));
    assert_eq!(refused(wrong).await, (400, "invalid".into()));
    let other = path.replace("tasks", "other");
    assert_eq!(refused(home.ask(Method::GET, &other)).await, (404, "not_found".into()));
}

#[tokio::test]
async fn whoever_waits_hears_of_a_change_at_once() {
    let home = home().await;
    let path = collection(&home, "tasks", json!({ "tasks": {}, "votes": {} })).await;
    let after = home.get(&path).await["after"].as_str().unwrap().to_owned();
    let start = Instant::now();
    let changes = format!("{path}/changes?after={after}&wait=50");
    let waits = home.get(&changes);
    let adds = async {
        tokio::task::yield_now().await;
        // Nothing that this one waits for.
        created(add(&home, &path.replace("tasks", "votes"), "a", &json!(1))).await;
        created(add(&home, &path, "a", &json!(1))).await
    };
    let (news, added) = tokio::join!(waits, adds);
    assert_eq!(news["changed"], json!([added]));
    assert!(start.elapsed() < Duration::from_secs(20));
    let none = home.get(&format!("{path}/changes?after={}", news["after"].as_str().unwrap())).await;
    assert_eq!((&none["changed"], &none["after"]), (&json!([]), &news["after"]));
}

#[tokio::test]
async fn whoever_waits_hears_at_once_that_nothing_is_saved_anymore() {
    let home = home().await;
    let made = home.push("1", json!({ "tasks": {} })).await;
    let changes = format!("/artifacts/{}/data/tasks/changes?after=0&wait=50", made["id"].as_str().unwrap());
    let waits = tokio::spawn(refused(home.ask(Method::GET, &changes)));
    // Long enough for the request to wait.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waits.is_finished());
    created(next_there(&home, &made, "2").await).await;
    let answer = tokio::time::timeout(Duration::from_secs(20), waits).await;
    assert_eq!(answer.expect("it still waits").unwrap(), (404, "not_found".into()));
}

#[tokio::test]
async fn an_agent_hears_nothing_of_what_only_its_person_sees() {
    let home = home().await;
    let path = collection(&home, "answers", json!({ "answers": { "see": "own" } })).await;
    created(add(&home, &path, "a", &json!("secret"))).await;
    let changes = format!("{path}/changes?after=0");
    assert_eq!(home.get(&changes).await["changed"][0]["value"], "secret");
    assert_eq!(ok(home.agent(Method::GET, &path)).await["items"], json!([]));
    let told = ok(home.agent(Method::GET, &changes)).await;
    assert_eq!((&told["changed"], &told["removed"]), (&json!([]), &json!([])));
}

#[tokio::test]
async fn large_records_come_in_several_parts() {
    let home = home().await;
    let path = collection(&home, "notes", json!({ "notes": {} })).await;
    let large = json!("x".repeat(60 * 1024));
    for number in 0..20 {
        created(add(&home, &path, &number.to_string(), &large)).await;
    }
    let count = |page: &Value, name: &str| page[name].as_array().unwrap().len();
    let first = home.get(&path).await;
    let next = first["next"].as_str().unwrap();
    let second = home.get(&format!("{path}?cursor={next}")).await;
    assert!(second.get("next").is_none() && second.get("after").is_none());
    assert_eq!(count(&first, "items") + count(&second, "items"), 20);
    let news = home.get(&format!("{path}/changes?after=0")).await;
    let more = home.get(&format!("{path}/changes?after={}", news["after"].as_str().unwrap())).await;
    assert!(count(&news, "changed") < 20);
    assert_eq!(count(&news, "changed") + count(&more, "changed"), 20);
}

#[tokio::test]
async fn nothing_too_large_or_too_deep_is_saved() {
    let home = home().await;
    let path = collection(&home, "notes", json!({ "notes": {} })).await;
    for (value, expected) in [
        (format!("\"{}\"", "x".repeat(65 * 1024)), (413, "too_large")),
        (format!("\"{}\"", "x".repeat(3 * 1024 * 1024)), (413, "too_large")),
        (format!("{}{}", "[".repeat(200), "]".repeat(200)), (400, "invalid")),
        (format!("{}{}", "[".repeat(200_000), "]".repeat(200_000)), (400, "invalid")),
    ] {
        let ask = home.ask(Method::POST, &path).header("idempotency-key", "a");
        let ask = ask.header("content-type", "application/json").body(format!("{{\"value\":{value}}}"));
        let (status, code) = refused(ask).await;
        assert_eq!((status, code.as_str()), expected, "{} bytes", value.len());
    }
    assert_eq!(home.get(&path).await["items"], json!([]));
}

#[tokio::test]
async fn a_key_allows_no_more_than_the_user_chose() {
    let home = home().await;
    let path = collection(&home, "answers", json!({ "answers": { "see": "own" } })).await;
    let record = created(add(&home, &path, "a", &json!(1))).await;
    let one = format!("{path}/{}", record["id"].as_str().unwrap());
    let token = async |rights: &[Right]| {
        let rights: Rights = rights.iter().copied().collect();
        key(&home.hub, "Phone", KeyReach::Everything, rights).await.1
    };
    let (read, use_it) = (token(&[Right::Read]).await, token(&[Right::Read, Right::Use]).await);
    let ask = |token: &str, method: Method, path: &str| {
        let ask = home.plain(method, &format!("/common-artifacts/v1{path}")).bearer_auth(token);
        ask.header("common-artifacts-for", "person").header("idempotency-key", "b")
    };
    let value = json!({ "value": 2 });
    let reader = |method, path: &str| ask(&read, method, path);
    assert_eq!(ok(reader(Method::GET, &path)).await["items"].as_array().unwrap().len(), 1);
    for ask in [
        reader(Method::POST, &path).json(&value),
        reader(Method::PUT, &one).header("if-match", "1").json(&value),
        reader(Method::DELETE, &one),
    ] {
        assert_eq!(refused(ask).await, (403, "not_allowed".into()));
    }
    created(ask(&use_it, Method::POST, &path).json(&value)).await;
    let nobody = home.plain(Method::GET, &format!("/common-artifacts/v1{path}"));
    assert_eq!(refused(nobody).await, (401, "not_signed_in".into()));
}

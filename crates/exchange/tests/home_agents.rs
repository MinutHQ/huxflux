//! What agents in other systems start with, and what they never hear.

use huxflux_access::KeyReach;
use huxflux_artifacts::allow_agents;
use huxflux_commonartifacts::Rights;
use huxflux_kernel::FileHash;
use huxflux_policy::Caller::User;
use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{Home, created, home, key, ok, refused};

/// Pushed by the person, and nobody has decided anything about it yet.
async fn new(home: &Home, html: &str) -> Value {
    let content = json!({ "space": "general", "manifest": home.package(html, Value::Null).await });
    created(home.ask(Method::POST, "/artifacts").header("idempotency-key", html).json(&content)).await
}

async fn missing(home: &Home, is_agent: bool, hash: &str) -> bool {
    let path = "/spaces/general/missing";
    let ask = if is_agent { home.agent(Method::POST, path) } else { home.ask(Method::POST, path) };
    ok(ask.json(&json!({ "sha256": [hash] }))).await["sha256"] == json!([hash])
}

#[tokio::test]
async fn agents_go_on_with_what_their_system_pushed_until_the_user_decides() {
    let home = home().await;
    let made = new(&home, "1").await;
    let start = json!(["read", "write"]);
    assert_eq!(made["access"]["agents"], start);
    let path = format!("/artifacts/{}", made["id"].as_str().unwrap());
    assert_eq!(ok(home.agent(Method::GET, &path)).await["access"]["agents"], start);
    let comment = home
        .agent(Method::POST, &format!("{path}/comments"))
        .header("idempotency-key", "a")
        .json(&json!({ "version": made["current"], "text": "Hi" }));
    assert_eq!(refused(comment).await, (403, "not_allowed".into()));
    assert_eq!(ok(home.agent(Method::GET, "/artifacts")).await["items"].as_array().unwrap().len(), 1);

    let (_, other) = key(&home.hub, "Phone", KeyReach::Everything, Rights::all()).await;
    let other = |audience: &str, path: &str| {
        let ask = home.plain(Method::GET, &format!("/common-artifacts/v1{path}")).bearer_auth(&other);
        ask.header("common-artifacts-for", audience)
    };
    assert_eq!(refused(other("agent", &path)).await, (404, "not_found".into()));
    assert_eq!(ok(other("agent", "/artifacts")).await["items"], json!([]));
    let seen = ok(other("person", &path)).await;
    assert_eq!(seen["access"]["agents"], json!([]), "it is about the system that asks");

    let id = made["id"].as_str().unwrap().parse().unwrap();
    home.hub.write(move |tx| allow_agents(tx, User, id, &[].into_iter().collect())).await.unwrap();
    assert_eq!(refused(home.agent(Method::GET, &path)).await, (404, "not_found".into()));
    let again = home.package("1", Value::Null).await;
    let again = json!({ "space": "general", "manifest": again });
    let again = home.agent(Method::POST, "/artifacts").header("idempotency-key", "1").json(&again);
    assert_eq!(refused(again).await, (400, "invalid".into()), "and doesn't say what it was for");
}

#[tokio::test]
async fn an_agent_never_hears_what_only_the_person_has_sent() {
    let home = home().await;
    let hash = home.upload("secret").await;
    assert!(!missing(&home, false, &hash).await && missing(&home, true, &hash).await);
    let file = json!({ "path": "index.html", "type": "text/html", "size": 6, "sha256": hash });
    let manifest = json!({
        "format": 1, "kind": "html", "title": "Page", "entry": "index.html", "text": "a", "files": [file],
    });
    let content = json!({ "space": "general", "manifest": manifest.to_string() });
    let push =
        |key: &str| home.agent(Method::POST, "/artifacts").header("idempotency-key", key).json(&content);
    assert_eq!(refused(push("a")).await, (409, "missing_files".into()));

    let path = format!("/spaces/general/files/{hash}");
    ok(home.agent(Method::PUT, &path).body("secret")).await;
    assert!(!missing(&home, true, &hash).await);
    created(push("b")).await;
}

#[tokio::test]
async fn what_an_agent_sent_or_may_read_is_not_missing() {
    let home = home().await;
    let made = new(&home, "readable").await;
    let hash = FileHash::of(b"readable").to_string();
    assert!(!missing(&home, true, &hash).await, "it is in something that they may read");
    let id = made["id"].as_str().unwrap().parse().unwrap();
    home.hub.write(move |tx| allow_agents(tx, User, id, &[].into_iter().collect())).await.unwrap();
    assert!(missing(&home, true, &hash).await);

    let hash = FileHash::of(b"theirs").to_string();
    ok(home.agent(Method::PUT, &format!("/spaces/general/files/{hash}")).body("theirs")).await;
    assert!(!missing(&home, true, &hash).await);
}

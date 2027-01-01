use axum::Router;
use huxflux_access::{authenticate_connection, bot_author, links};
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::support::{REDIRECT, choice, pair};

#[tokio::test]
async fn one_sign_in_sets_up_both_directions() {
    let pair = pair().await;
    let proposal = pair.proposal().await;
    assert_eq!(proposal["system"], "Northwind");
    assert_eq!(proposal["person"], json!({ "id": "robin", "name": "Robin" }));
    assert_eq!(proposal["bots"][0]["people"][0]["name"], "Kim");
    assert_eq!(proposal["can_reach_hub"], true);
    assert!(pair.hub.read(links).await.is_empty(), "the user hasn't agreed");
    assert!(pair.other.link().is_none() && pair.bots().await.is_empty());

    let new = json!({ "proposal": proposal["id"], "bots": [choice("helper")] });
    let made = pair.app.post("/v1/links", &new).await;
    let all = pair.app.get("/v1/links").await.1;
    assert_eq!(all[0]["state"], "connecting", "{all}");
    pair.work().await;
    let link = pair.other.link().unwrap();
    assert_eq!(link["address"], "https://hub.example/a2a");
    let key = pair.other.key("helper").unwrap();
    let all = pair.app.get("/v1/links").await.1;
    assert_eq!((&all[0]["id"], &all[0]["state"]), (&made["id"], &json!("connected")));
    assert!(!all.to_string().contains("token"), "{all}");

    let (bot, name) = pair.bots().await.remove(0);
    assert_eq!(name, "Helper");
    let of_key = pair.hub.read(move |connection| authenticate_connection(connection, &key)).await;
    assert_eq!(of_key.id, bot);
    let author = pair.hub.read(move |connection| bot_author(connection, bot)).await;
    assert_eq!(author.system.as_deref(), Some("Northwind"));
    assert!(author.picture.is_some(), "the hub keeps it");
}

#[tokio::test]
async fn keys_are_sent_once_and_kept_encrypted_until_then() {
    let pair = pair().await;
    pair.agree(&["helper"]).await;
    let saved = pair.hub.read(|connection| {
        let sql = "SELECT token || key FROM links_systems JOIN links_bots USING (link)";
        Ok(connection.query_row(sql, [], |row| row.get::<_, String>(0))?)
    });
    let saved = saved.await;
    assert!(!saved.contains("token-1") && !saved.contains("refresh"), "{saved}");
    pair.work().await;
    let key = pair.other.key("helper").unwrap();
    assert!(!saved.contains(&key));
    *pair.address.lock().unwrap() = None;
    pair.work().await;
    let link = pair.other.link().unwrap();
    assert_eq!(link, json!({ "address": null, "agents": [{ "id": "helper" }] }));
    assert_eq!(pair.app.get("/v1/links").await.1[0]["state"], "one_way");
}

async fn refusal(app: &Client, path: &str, content: &Value) -> String {
    app.refused(Method::POST, path, content).await.1
}

#[tokio::test]
async fn what_the_user_did_not_see_is_not_linked() {
    let pair = pair().await;
    let link = async |new: Value| refusal(&pair.app, "/v1/links", &new).await;
    let bots = json!([choice("helper")]);
    assert_eq!(link(json!({ "proposal": "guess", "bots": bots })).await, "proposal_not_found");
    let id = pair.proposal().await["id"].clone();
    assert_eq!(link(json!({ "proposal": id, "bots": [] })).await, "no_bots");
    assert_eq!(link(json!({ "proposal": id, "bots": [choice("secret")] })).await, "bot_not_found");
    // Nothing of a refused one stays.
    assert!(pair.hub.read(links).await.is_empty() && pair.bots().await.is_empty());
    pair.app.post("/v1/links", &json!({ "proposal": id, "bots": bots })).await;
    let again = pair.proposal().await["id"].clone();
    assert_eq!(link(json!({ "proposal": again, "bots": bots })).await, "already_linked");
    let finish = json!({ "address": format!("{REDIRECT}?code=a&state=b") });
    assert_ne!(refusal(&pair.app, "/v1/links/sign-in/finish", &finish).await, "");
}

#[tokio::test]
async fn a_system_without_the_protocol_is_refused_before_anyone_signs_in() {
    let pair = pair().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://localhost:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, Router::new()).await });
    let new = json!({ "url": url, "redirect_uri": REDIRECT });
    assert_eq!(refusal(&pair.app, "/v1/links/sign-in", &new).await, "broken_answer");
    for inside in ["http://10.0.0.7", "http://example.com"] {
        let new = json!({ "url": inside, "redirect_uri": REDIRECT });
        assert_eq!(refusal(&pair.app, "/v1/links/sign-in", &new).await, "invalid_address", "{inside}");
    }
}

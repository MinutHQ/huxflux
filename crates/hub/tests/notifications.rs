use axum::{Router, body::Bytes, extract::State};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::mpsc, time::timeout};

use crate::support::{SOON, hub, local_client, start};

/// A webhook on this computer, and what it gets.
async fn receiver() -> (String, mpsc::Receiver<Value>) {
    let (sender, received) = mpsc::channel(10);
    let receive = async |State(sender): State<mpsc::Sender<Value>>, body: Bytes| {
        sender.send(serde_json::from_slice(&body).unwrap()).await.unwrap();
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    let app = Router::new().fallback(receive).with_state(sender);
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, received)
}

#[tokio::test]
async fn a_webhook_is_added_tried_and_removed() {
    let (url, mut received) = receiver().await;
    let home = hub().await;
    let client = &home.client;
    let new = json!({ "name": "nas", "way": "webhook", "address": { "url": url } });
    let added = client.post("/v1/notifications/devices", &new).await;
    assert!(added["secret"].as_str().unwrap().starts_with("whsec_"));
    let device = format!("/v1/notifications/devices/{}", added["id"].as_str().unwrap());
    client.request(Method::POST, &format!("{device}/test")).send().await.unwrap();
    let message = timeout(SOON, received.recv()).await.unwrap().unwrap();
    assert_eq!((&message["action"], &message["title"]), (&json!("show"), &json!("Huxflux")));

    let (_, overview) = client.get("/v1/notifications").await;
    assert_eq!(overview["devices"][0]["name"], "nas");
    let text = overview.to_string();
    assert!(!text.contains(&url) && !text.contains("whsec_"), "{text}");
    client.request(Method::DELETE, &device).send().await.unwrap();
    assert_eq!(client.get("/v1/notifications").await.1["devices"], json!([]));
}

#[tokio::test]
async fn choices_quiet_hours_and_the_hubs_key_are_kept() {
    let home = hub().await;
    let choice = json!({ "scope": "default", "kind": "finished", "wanted": false });
    home.client.post("/v1/notifications/choices", &choice).await;
    let hours = json!({ "from": "22:00:00", "to": "07:00:00", "zone": "Europe/Stockholm" });
    home.client.post("/v1/notifications/quiet-hours", &json!({ "hours": hours })).await;
    let (_, before) = home.client.get("/v1/notifications").await;
    assert_eq!(before["choices"], json!([choice]));
    assert_eq!(before["quiet_hours"], hours);
    assert!(before["ways"][0]["public_key"].is_string());

    home.hub.end().await;
    let hub = start(home.folder.path().into()).await;
    let client = local_client(&hub, &home.folder).await;
    assert_eq!(client.get("/v1/notifications").await.1, before);
}

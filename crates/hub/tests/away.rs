//! The user's phone hears from the relay that the hub is away, and that it is back.

use std::{sync::Arc, time::Duration};

use axum::{Router, extract::State, http::HeaderMap};
use huxflux_relay::Limits;
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::json;
use tokio::{
    net::TcpListener,
    sync::{Mutex, mpsc},
    time::{sleep, timeout},
};

use crate::{
    remote::{relay_with, until, use_relay},
    support::{SOON, hub, local_client, start},
};

/// The keys of the example in RFC 8291.
const PUBLIC: &str =
    "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

/// A push service on this computer. Gives the topic and urgency of each message.
async fn push_service() -> (String, mpsc::UnboundedReceiver<(String, String)>) {
    let (sender, received) = mpsc::unbounded_channel();
    let receive = async |State(sender): State<mpsc::UnboundedSender<_>>, headers: HeaderMap| {
        let header = |name: &str| headers.get(name).unwrap().to_str().unwrap().to_owned();
        assert!(header("authorization").starts_with("vapid "));
        sender.send((header("topic"), header("urgency"))).unwrap();
    };
    let app = Router::new().fallback(receive).with_state(sender);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/phone", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, received)
}

async fn add_phone(client: &Client, endpoint: &str) {
    let address = json!({ "endpoint": endpoint, "keys": { "p256dh": PUBLIC, "auth": AUTH } });
    let phone = json!({ "name": "Phone", "way": "web_push", "address": address, "can_take_back": true });
    client.post("/v1/notifications/devices", &phone).await;
}

async fn wants(client: &Client, wanted: bool) {
    let choice = json!({ "scope": "default", "kind": "away", "wanted": wanted });
    let (status, answer) = client.send(Method::POST, "/v1/notifications/choices", &choice).await;
    assert!(status.is_success(), "{answer}");
}

#[tokio::test]
async fn a_phone_hears_that_the_hub_is_away_only_if_the_user_wants_that() {
    let limits = Limits { away: Some(Duration::ZERO), push_anywhere: true, ..Limits::default() };
    let ((url, relay), mut home) = (relay_with("127.0.0.1:0", limits).await, hub().await);
    let (endpoint, received) = push_service().await;
    let received = Arc::new(Mutex::new(received));
    add_phone(&home.client, &endpoint).await;
    use_relay(&home, &url).await;

    let next = async || timeout(SOON, async { received.lock().await.recv().await.unwrap() }).await.unwrap();
    for wanted in [false, true] {
        wants(&home.client, wanted).await;
        // What is for the relay is on its way by itself.
        sleep(Duration::from_millis(300)).await;
        home.hub.end().await;
        sleep(Duration::from_millis(100)).await;
        relay.tell_of_absences().await;
        relay.tell_of_absences().await;
        if wanted {
            let (topic, urgency) = next().await;
            assert_eq!(urgency, "high");
            home.hub = start(home.folder.path().into()).await;
            assert_eq!(next().await, (topic, "low".into()), "once the hub is back, it is taken back");
        } else {
            assert!(received.lock().await.try_recv().is_err());
            home.hub = start(home.folder.path().into()).await;
        }
        home.client = local_client(&home.hub, &home.folder).await;
        until(&home.client, "connected").await;
    }
    home.hub.end().await;
}

#[tokio::test]
async fn a_relay_that_the_user_leaves_tells_nobody() {
    let limits = Limits { away: Some(Duration::ZERO), push_anywhere: true, ..Limits::default() };
    let ((url, relay), home) = (relay_with("127.0.0.1:0", limits).await, hub().await);
    let (endpoint, mut received) = push_service().await;
    add_phone(&home.client, &endpoint).await;
    wants(&home.client, true).await;
    use_relay(&home, &url).await;
    sleep(Duration::from_millis(300)).await;
    home.client.post("/v1/remote", &json!({ "relay": null })).await;
    until(&home.client, "off").await;
    sleep(Duration::from_millis(100)).await;
    relay.tell_of_absences().await;
    sleep(Duration::from_millis(100)).await;
    assert!(received.try_recv().is_err());
    home.hub.end().await;
}

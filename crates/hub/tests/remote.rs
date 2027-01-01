//! An app far away, through a real relay on this computer. Its requests are the same as at home.

use std::time::Duration;

use huxflux_kernel::SpoolId;
use huxflux_protocol::PROTOCOL_VERSION;
use huxflux_relay::{Limits, Relay, routes};
use huxflux_testkit::{Client, Phone, identity};
use huxflux_tunnel::{Link, PublicKey};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{sleep, timeout},
};

use crate::support::{Home, SOON, hub, local_client, start};

fn text(content: &Value, field: &str) -> String {
    content.get(field).and_then(Value::as_str).unwrap().into()
}

pub(crate) async fn relay(listen: &str) -> (String, Relay) {
    relay_with(listen, Limits::default()).await
}

pub(crate) async fn relay_with(listen: &str, limits: Limits) -> (String, Relay) {
    let relay = Relay::new(limits);
    let listener = TcpListener::bind(listen).await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let app = routes(relay.clone());
    let stopping = relay.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { stopping.stopped().cancelled().await })
            .await
    });
    (url, relay)
}

/// Waits until the hub says that it is connected, or not.
pub(crate) async fn until(client: &Client, state: &str) -> Value {
    let waiting = async {
        loop {
            let (_, remote) = client.get("/v1/remote").await;
            if text(&remote, "state") == state {
                return remote;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

pub(crate) async fn use_relay(home: &Home, url: &str) {
    let done = home.client.request(Method::POST, "/v1/remote").json(&json!({ "relay": url })).send().await;
    assert!(done.unwrap().status().is_success());
    until(&home.client, "connected").await;
}

async fn link(home: &Home) -> Link {
    let created = home.client.post("/v1/remote/links", &Value::Null).await;
    text(&created, "link").parse().unwrap()
}

#[tokio::test]
async fn an_app_is_paired_from_anywhere_and_then_uses_the_whole_api() {
    let (home, (url, _relay)) = (hub().await, relay("127.0.0.1:0").await);
    use_relay(&home, &url).await;
    let link = link(&home).await;
    let mut phone = Phone::new(&link, identity()).await;
    let early = phone.client().refused(Method::GET, "/v1/tasks", &Value::Null).await;
    assert_eq!(early, (403, "not_paired".into()));
    phone.pair(&link).await;
    let client = phone.client();
    client.post("/v1/tasks", &json!({ "title": "From the train" })).await;
    assert_eq!(home.client.get("/v1/tasks").await.1[0]["title"], "From the train");
    let without = Client::new(&phone.url, None).refused(Method::GET, "/v1/tasks", &Value::Null).await;
    assert_eq!(without.0, 401, "the key opens the connection, and the token the API");
    home.hub.end().await;
}

#[tokio::test]
async fn a_removed_app_is_cut_off_at_once() {
    let (home, (url, _relay)) = (hub().await, relay("127.0.0.1:0").await);
    use_relay(&home, &url).await;
    let link = link(&home).await;
    let mut phone = Phone::new(&link, identity()).await;
    let id = phone.pair(&link).await;
    let mut open = phone.app.connect().await.unwrap();
    // Answered, so the hub knows this connection.
    let mut follower = phone.client().follow("").await;
    let removed = home.client.request(Method::DELETE, &format!("/v1/clients/{id}")).send().await.unwrap();
    assert!(removed.status().is_success());
    let mut rest = Vec::new();
    let ended = open.read_to_end(&mut rest);
    timeout(SOON, ended).await.unwrap().ok();
    while follower.next().await.is_some() {}
    let again = phone.client().refused(Method::GET, "/v1/tasks", &Value::Null).await;
    assert_eq!(again, (403, "not_paired".into()));
}

#[tokio::test]
async fn after_a_lost_connection_an_app_goes_on_from_its_last_event() {
    let (home, (url, relay_server)) = (hub().await, relay("127.0.0.1:0").await);
    use_relay(&home, &url).await;
    let link = link(&home).await;
    let mut phone = Phone::new(&link, identity()).await;
    phone.pair(&link).await;
    let mut events = phone.client().follow("?topics=task").await;
    home.client.post("/v1/tasks", &json!({ "title": "one" })).await;
    let last = events.next().await.unwrap().id.unwrap();
    relay_server.stop();
    while events.next().await.is_some() {}
    home.client.post("/v1/tasks", &json!({ "title": "two" })).await;

    let address = url.trim_start_matches("http://").trim_end_matches('/');
    let _relay = relay(address).await;
    until(&home.client, "connected").await;
    let mut events = phone.client().follow(&format!("?topics=task&after={last}")).await;
    assert_eq!(events.next().await.unwrap().data["data"]["title"], "two");
}

#[tokio::test]
async fn the_relay_and_the_apps_are_kept_and_access_ends_when_it_is_switched_off() {
    let (home, (url, _relay)) = (hub().await, relay("127.0.0.1:0").await);
    assert_eq!(home.client.get("/v1/remote").await.1["state"], "off");
    use_relay(&home, &url).await;
    let link = link(&home).await;
    let mut phone = Phone::new(&link, identity()).await;
    phone.pair(&link).await;
    let Home { folder, hub, .. } = home;
    hub.end().await;
    let hub = start(folder.path().into()).await;
    let client = local_client(&hub, &folder).await;
    until(&client, "connected").await;
    let mut events = phone.client().follow("").await;
    client.request(Method::POST, "/v1/remote").json(&json!({})).send().await.unwrap();
    until(&client, "off").await;
    while events.next().await.is_some() {}
    assert!(phone.app.connect().await.is_err());
}

#[tokio::test]
async fn an_app_from_home_can_go_out_and_nobody_can_pretend_to_be_the_hub() {
    let (home, (url, _relay)) = (hub().await, relay("127.0.0.1:0").await);
    use_relay(&home, &url).await;
    let mut link = link(&home).await;
    let own = identity();
    let paired = home.client.post("/v1/pairing-codes", &json!({ "device": "client" })).await;
    let content = json!({ "code": paired["code"], "name": "laptop" });
    let laptop = home.client.post("/v1/clients/pair", &content).await;
    let token = laptop["token"].as_str().unwrap().to_owned();
    let near = Client::new(&home.hub.url, Some(token.clone()));
    let key = json!({ "key": own.public() });
    assert!(
        near.request(Method::POST, "/v1/remote/key").json(&key).send().await.unwrap().status().is_success()
    );
    let mut far = Phone::new(&link, own.clone()).await;
    far.token = Some(token);
    assert_eq!(far.client().get("/v1/tasks").await.1, json!([]));

    link.key = identity().public();
    let fooled: PublicKey = link.key;
    assert_ne!(fooled, far.app.key);
    let refused = Phone::new(&link, own).await.app.connect().await;
    assert_eq!(refused.err().unwrap().code(), "not_secure");
}

/// As a WebSocket message with a mask of zeros, and returns once the hub has answered.
async fn say_hello(open: &mut reqwest::Upgraded) {
    let hello = json!({ "type": "hello", "protocol": PROTOCOL_VERSION, "version": "1.0.0",
        "spool": SpoolId::generate(), "newest_event": 0 });
    let text = hello.to_string();
    let mut frame = vec![0x81, 0xfe];
    frame.extend(u16::try_from(text.len()).unwrap().to_be_bytes());
    frame.extend([0; 4]);
    frame.extend(text.as_bytes());
    open.write_all(&frame).await.unwrap();
    let mut answer = [0; 512];
    let length = timeout(SOON, open.read(&mut answer)).await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&answer[..length]).contains("welcome"));
}

/// What a runner does: a code, then its token, and nothing else.
#[tokio::test]
async fn a_machine_far_away_uses_only_what_a_runner_needs() {
    let (home, (url, _relay)) = (hub().await, relay("127.0.0.1:0").await);
    use_relay(&home, &url).await;
    let mut far = Phone::new(&link(&home).await, identity()).await;
    let code = home.client.post("/v1/pairing-codes", &json!({ "device": "machine" })).await;
    let content = json!({ "code": code["code"], "name": "box" });
    let paired = far.client().post("/v1/machines/pair", &content).await;
    let (id, token) = (text(&paired, "id"), text(&paired, "token"));
    far.token = Some(token);
    assert_eq!(far.client().post("/v1/uploads", &json!({ "files": [] })).await["files"], json!([]));
    for (method, path) in
        [(Method::GET, "/v1/tasks"), (Method::GET, "/v1/machines"), (Method::GET, "/v1/events")]
    {
        let refused = far.client().refused(method, path, &Value::Null).await;
        assert_eq!(refused, (403, "not_paired".into()), "{path}");
    }

    let socket = async |url: &str, token: &str| {
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let request = http.get(format!("{url}/v1/runner")).bearer_auth(token).header("connection", "upgrade");
        let request = request.header("upgrade", "websocket").header("sec-websocket-version", "13");
        request.header("sec-websocket-key", key).send().await.unwrap()
    };
    assert_eq!(socket(&far.url, "wrong").await.status(), 401);
    let token = far.token.clone().unwrap();
    let mut silent = socket(&far.url, &token).await.upgrade().await.unwrap();
    let mut open = socket(&far.url, &token).await.upgrade().await.unwrap();
    say_hello(&mut open).await;
    let removed = home.client.request(Method::DELETE, &format!("/v1/machines/{id}")).send().await.unwrap();
    assert!(removed.status().is_success());
    for connection in [&mut open, &mut silent] {
        let mut rest = Vec::new();
        let ended = connection.read_to_end(&mut rest);
        timeout(Duration::from_secs(5), ended).await.expect("it is cut off at once").ok();
    }
    assert_eq!(socket(&far.url, &token).await.status(), 401);
}

#[tokio::test]
async fn a_machines_connection_ends_with_the_relay_and_an_apps_token_opens_nothing() {
    let (home, (url, _relay)) = (hub().await, relay("127.0.0.1:0").await);
    use_relay(&home, &url).await;
    let mut far = Phone::new(&link(&home).await, identity()).await;
    let code = home.client.post("/v1/pairing-codes", &json!({ "device": "client" })).await;
    let content = json!({ "code": code["code"], "name": "laptop" });
    far.token = Some(text(&home.client.post("/v1/clients/pair", &content).await, "token"));
    let files = json!({ "files": [] });
    let stolen = far.client().refused(Method::POST, "/v1/uploads", &files).await;
    assert_eq!(stolen, (403, "not_paired".into()), "it needs a key too");
    far.token = None;

    let code = home.client.post("/v1/pairing-codes", &json!({ "device": "machine" })).await;
    let content = json!({ "code": code["code"], "name": "box" });
    let token = text(&far.client().post("/v1/machines/pair", &content).await, "token");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = http.get(format!("{}/v1/runner", far.url)).bearer_auth(token);
    let request = request.header("connection", "upgrade").header("upgrade", "websocket");
    let request =
        request.header("sec-websocket-version", "13").header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
    let mut open = request.send().await.unwrap().upgrade().await.unwrap();
    home.client.request(Method::POST, "/v1/remote").json(&json!({})).send().await.unwrap();
    let mut rest = Vec::new();
    let ended = open.read_to_end(&mut rest);
    timeout(SOON, ended).await.expect("no machine is left behind").ok();
}

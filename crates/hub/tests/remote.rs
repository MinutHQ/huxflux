//! An app far away, through a real relay on this computer. Its requests are the same as at home.

use std::sync::Arc;

use huxflux_relay::{Limits, Relay, routes};
use huxflux_testkit::Client;
use huxflux_tunnel::{App, Identity, Link, PublicKey};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::{
    io::copy_bidirectional,
    net::TcpListener,
    task::JoinSet,
    time::{sleep, timeout},
};

use crate::support::{Home, SOON, hub, local_client, start};

fn text(content: &Value, field: &str) -> String {
    content.get(field).and_then(Value::as_str).unwrap().into()
}

async fn relay(listen: &str) -> (String, Relay) {
    let relay = Relay::new(Limits::default());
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
async fn until(client: &Client, state: &str) -> Value {
    let waiting = async {
        loop {
            let (_, remote) = client.get("/v1/remote").await;
            if text(&remote, "state") == state {
                return remote;
            }
            sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

async fn use_relay(home: &Home, url: &str) {
    let done = home.client.request(Method::POST, "/v1/remote").json(&json!({ "relay": url })).send().await;
    assert!(done.unwrap().status().is_success());
    until(&home.client, "connected").await;
}

async fn link(home: &Home) -> Link {
    let created = home.client.post("/v1/remote/links", &Value::Null).await;
    text(&created, "link").parse().unwrap()
}

fn identity() -> Identity {
    Identity::new(&Identity::generate().unwrap()).unwrap()
}

/// Makes the hub look as if it was on the app's own computer. A client can then be used as at home.
struct Phone {
    app: Arc<App>,
    url: String,
    token: Option<String>,
    _forwarding: JoinSet<()>,
}

impl Phone {
    async fn new(link: &Link, identity: Identity) -> Self {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let (relay, hub, key) = (link.relay.clone(), link.hub.clone(), link.key);
        let app = Arc::new(App { http, relay, hub, key, identity, session: None });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mut forwarding = JoinSet::new();
        let used = Arc::clone(&app);
        forwarding.spawn(async move {
            let mut connections = JoinSet::new();
            while let Ok((mut near, _)) = listener.accept().await {
                let app = Arc::clone(&used);
                connections.spawn(async move {
                    if let Ok(mut far) = app.connect().await {
                        copy_bidirectional(&mut near, &mut far).await.ok();
                    }
                });
            }
        });
        Self { app, url, token: None, _forwarding: forwarding }
    }

    /// With connections of its own, as after a restart of the app.
    fn client(&self) -> Client {
        Client::new(&self.url, self.token.clone())
    }

    async fn pair(&mut self, link: &Link) -> String {
        let content = json!({ "code": link.code, "name": "phone" });
        let paired = self.client().post("/v1/clients/pair", &content).await;
        self.token = Some(text(&paired, "token"));
        text(&paired, "id")
    }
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
    let ended = tokio::io::AsyncReadExt::read_to_end(&mut open, &mut rest);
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
    let far = Phone { token: Some(token), ..Phone::new(&link, own.clone()).await };
    assert_eq!(far.client().get("/v1/tasks").await.1, json!([]));

    link.key = identity().public();
    let fooled: PublicKey = link.key;
    assert_ne!(fooled, far.app.key);
    let refused = Phone::new(&link, own).await.app.connect().await;
    assert_eq!(refused.err().unwrap().code(), "not_secure");
}

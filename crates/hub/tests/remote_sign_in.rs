//! A hub at a relay that people sign in to, with an identity provider on this computer.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use axum::{
    extract::Request,
    http::StatusCode,
    middleware::{Next, from_fn},
    response::IntoResponse,
};
use huxflux_relay::{Clock, Limits, Relay, SignIn, SignInSettings, routes};
use huxflux_testkit::{Browser, Client, IdentityProvider, RELAY_ID, RELAY_SECRET};
use huxflux_tunnel::{App, Identity, Link, Session, sign_in};
use reqwest::Method;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    net::TcpListener,
    time::{sleep, timeout},
};

use crate::support::{SOON, hub, local_client, start};

struct World {
    provider: IdentityProvider,
    relay: Relay,
    url: String,
    folder: TempDir,
    sign_outs: Arc<SignOuts>,
}

#[derive(Default)]
struct SignOuts {
    refused: AtomicBool,
    done: AtomicUsize,
}

async fn world() -> World {
    let (provider, folder) = (IdentityProvider::start().await, TempDir::new().unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let settings = SignInSettings {
        url: url.parse().unwrap(),
        issuer: provider.issuer.clone(),
        client_id: RELAY_ID.into(),
        client_secret: RELAY_SECRET.into(),
        users: "example.com".parse().unwrap(),
        file: folder.path().join("relay.db"),
        clock: Clock::default(),
    };
    let relay = Relay::with_sign_in(Limits::default(), SignIn::open(settings).await.unwrap());
    let sign_outs = Arc::new(SignOuts::default());
    let seen = Arc::clone(&sign_outs);
    let app = routes(relay.clone()).layer(from_fn(move |request: Request, next: Next| {
        let seen = Arc::clone(&seen);
        async move {
            let sign_out = request.uri().path().ends_with("/revoke");
            if sign_out && seen.refused.load(SeqCst) {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            let answer = next.run(request).await;
            seen.done.fetch_add(usize::from(sign_out), SeqCst);
            answer
        }
    }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    World { provider, relay, url, folder, sign_outs }
}

async fn until(client: &Client, path: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    let waiting = async {
        loop {
            let (_, data) = client.get(path).await;
            if wanted(&data) {
                return data;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

async fn sign_hub_in(client: &Client) {
    let started = client.post("/v1/remote/sign-in", &json!({})).await;
    let page = Browser::default().sign_in(started.get("address").and_then(Value::as_str).unwrap()).await;
    assert_eq!(page.status, 200, "{}", page.text);
    until(client, "/v1/remote", |remote| remote["state"] == "connected").await;
}

#[tokio::test]
async fn the_hub_signs_in_and_its_user_finds_it_by_name_but_still_has_to_pair() {
    let (world, home) = (world().await, hub().await);
    let client = &home.client;
    let early = client.refused(Method::POST, "/v1/remote/sign-in", &json!({})).await;
    assert_eq!(early, (409, "no_relay".into()));
    client.post("/v1/remote", &json!({ "relay": world.url })).await;
    until(client, "/v1/remote", |remote| remote["state"] == "signed_out").await;
    let needs = until(client, "/v1/needs-you", |needs| needs[0]["kind"] == "sign_in").await;
    let answer = &needs[0]["answers"][0];
    assert_eq!((&answer["address"], &answer["body"]), (&json!("/v1/remote/sign-in"), &Value::Null));
    assert_eq!(answer["opens_page"], true);
    assert_eq!(needs[0]["answer_at"], "/v1/remote/sign-in");
    client.post("/v1/tasks", &json!({ "title": "Nothing at home needs the relay" })).await;
    sign_hub_in(client).await;
    let remote = client.get("/v1/remote").await.1;
    assert_eq!(remote["account"], "alice@example.com");
    assert!(!remote.to_string().contains("huxflux_relay"), "its token stays in the hub");
    until(client, "/v1/needs-you", |needs| needs == &json!([])).await;

    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let started = sign_in(&http, &world.url.parse().unwrap(), "phone").await.unwrap();
    Browser::default().sign_in(started.address.as_str()).await;
    let refresh = timeout(SOON, started.wait()).await.unwrap().unwrap().refresh;
    let session = Session::new(http.clone(), world.url.parse().unwrap(), refresh);
    let listed = async {
        loop {
            match session.hubs().await.unwrap().as_slice() {
                [hub] if !hub.name.is_empty() => return hub.clone(),
                _ => sleep(Duration::from_millis(5)).await,
            }
        }
    };
    let found = timeout(SOON, listed).await.unwrap();
    assert_eq!(found.hub, remote["hub"]);

    // The relay could have made up this list, so being signed in opens nothing.
    let link = client.post("/v1/remote/links", &Value::Null).await;
    let link: Link = link["link"].as_str().unwrap().parse().unwrap();
    let identity = Identity::new(&Identity::generate().unwrap()).unwrap();
    let app = App {
        http,
        relay: link.relay,
        hub: found.hub,
        key: link.key,
        identity,
        session: Some(session),
        pass: None,
    };
    let ask = async |request: &str| {
        let mut connection = app.connect().await.unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut connection, request.as_bytes()).await.unwrap();
        tokio::io::AsyncWriteExt::flush(&mut connection).await.unwrap();
        let mut answer = Vec::new();
        let read = tokio::io::AsyncReadExt::read_to_end(&mut connection, &mut answer);
        // The hub may end the connection without a goodbye.
        timeout(SOON, read).await.unwrap().ok();
        String::from_utf8(answer).unwrap()
    };
    let answer = ask("GET /v1/tasks HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").await;
    assert!(answer.contains("not_paired"), "{answer}");
    let stranger = App { session: None, ..app.clone() };
    assert_eq!(stranger.connect().await.err().unwrap().code(), "sign_in_required");
    home.hub.end().await;
}

#[tokio::test]
async fn when_the_sign_in_ends_the_user_hears_about_it_and_can_sign_in_again() {
    let (world, home) = (world().await, hub().await);
    let client = &home.client;
    client.post("/v1/remote", &json!({ "relay": world.url })).await;
    until(client, "/v1/remote", |remote| remote["state"] == "signed_out").await;
    sign_hub_in(client).await;
    let address = client.get("/v1/remote").await.1["hub"].clone();
    SignIn::sign_out(&world.folder.path().join("relay.db"), "alice@example.com").await.unwrap();
    world.relay.tidy().await.unwrap();
    until(client, "/v1/remote", |remote| remote["state"] == "signed_out").await;
    until(client, "/v1/needs-you", |needs| needs[0]["kind"] == "sign_in").await;
    // With another address of the same person.
    world.provider.person("1", "alice.new@example.com");
    sign_hub_in(client).await;
    let remote = client.get("/v1/remote").await.1;
    assert_eq!((&remote["hub"], &remote["account"]), (&address, &json!("alice.new@example.com")));

    client.post("/v1/remote", &json!({})).await;
    until(client, "/v1/remote", |remote| remote["state"] == "off").await;
    // It signs itself out before it stops, even if it has only just heard of the choice.
    home.hub.end().await;
    let file = world.folder.path().join("relay.db");
    assert_eq!(SignIn::sign_out(&file, "alice.new@example.com").await.unwrap(), 0);
}

#[tokio::test]
async fn a_sign_in_that_the_relay_could_not_end_ends_after_the_next_start() {
    let (world, home) = (world().await, hub().await);
    home.client.post("/v1/remote", &json!({ "relay": world.url })).await;
    until(&home.client, "/v1/remote", |remote| remote["state"] == "signed_out").await;
    sign_hub_in(&home.client).await;
    world.sign_outs.refused.store(true, SeqCst);
    home.client.post("/v1/remote", &json!({})).await;
    home.hub.end().await;
    assert_eq!(world.sign_outs.done.load(SeqCst), 0);

    world.sign_outs.refused.store(false, SeqCst);
    let hub = start(home.folder.path().into()).await;
    let client = local_client(&hub, &home.folder).await;
    assert_eq!(client.get("/v1/remote").await.1["state"], "off");
    let ended = async {
        while world.sign_outs.done.load(SeqCst) == 0 {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, ended).await.expect("the hub should still end its sign-in");
    hub.end().await;
    assert_eq!(world.sign_outs.done.load(SeqCst), 1, "and then forget it");
    let file = world.folder.path().join("relay.db");
    assert_eq!(SignIn::sign_out(&file, "alice@example.com").await.unwrap(), 0);
}

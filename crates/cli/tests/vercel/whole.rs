//! All of it together: the real hub, the plugin with its real limits, and a real runner in the sandbox.

use std::path::Path;

use huxflux_relay::{Clock, Limits, Relay, SignIn, SignInSettings};
use huxflux_testkit::{Browser, Client, IdentityProvider, RELAY_ID, RELAY_SECRET};
use huxflux_tunnel::{App, Identity, WayToHub};
use serde_json::{Value, json};

use super::server::{PROJECT, Server, TOKEN};
use crate::remote::relay;
use crate::support::{Computer, SOON, install, until, write_settings};

/// The example, but it asks the server on this computer.
fn copied(server: &Server) -> tempfile::TempDir {
    let copy = tempfile::tempdir().unwrap();
    for file in std::fs::read_dir(super::folder()).unwrap() {
        let path = file.unwrap().path();
        std::fs::copy(&path, copy.path().join(path.file_name().unwrap())).unwrap();
    }
    let manifest = copy.path().join("plugin.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let host = server.address.trim_start_matches("http://");
    let text = text
        .replace("\"main.ts\"]", &format!("\"main.ts\", {:?}]", server.address))
        .replace("api.vercel.com", host);
    std::fs::write(manifest, text).unwrap();
    copy
}

fn only(all: &Value) -> &Value {
    &all["sandboxes"][0]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_connects_from_a_sandbox_and_nothing_is_left_after_it() {
    let computer = Computer::new().await;
    let address = format!("http://{}", computer.address);
    write_settings(computer.home.path(), &json!({ "address": address })).await;
    a_worker_comes_and_goes(&computer, &Way::Direct).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_reaches_a_hub_at_home_through_its_relay() {
    let ((_relay, url), computer) = (relay().await, Computer::new().await);
    a_worker_comes_and_goes(&computer, &Way::Relay(url)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_comes_through_a_relay_that_asks_who_somebody_is() {
    let (provider, folder) = (IdentityProvider::start().await, tempfile::tempdir().unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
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
    tokio::spawn(huxflux_relay::serve(listener, relay, std::future::pending()));
    let computer = Computer::new().await;
    a_worker_comes_and_goes(&computer, &Way::SignIn(url)).await;
}

/// How the sandbox reaches the hub.
enum Way {
    Direct,
    Relay(String),
    SignIn(String),
}

impl Way {
    async fn open(&self, client: &Client) {
        let (Self::Relay(relay) | Self::SignIn(relay)) = self else { return };
        let problem = |all: &Value| all["kinds"][1]["problem"].as_str().unwrap_or_default().contains("relay");
        until(client, "/v1/sandboxes", problem).await;
        client.post("/v1/remote", &json!({ "relay": relay })).await;
        if let Self::SignIn(_) = self {
            until(client, "/v1/remote", |remote| remote["state"] == "signed_out").await;
            let started = client.post("/v1/remote/sign-in", &json!({})).await;
            let page = Browser::default().sign_in(started["address"].as_str().unwrap()).await;
            assert_eq!(page.status, 200, "{}", page.text);
        }
        until(client, "/v1/remote", |remote| remote["state"] == "connected").await;
    }
}

/// What the relay says to someone who has read everything in the sandbox.
async fn knock(address: &str) -> String {
    let WayToHub { relay, hub, key, pass } = address.parse().unwrap();
    let identity = Identity::new(&Identity::generate().unwrap()).unwrap();
    let app = App { http: reqwest::Client::new(), relay, hub, key, identity, session: None, pass };
    app.connect().await.err().map_or_else(String::new, |error| error.code().to_owned())
}

async fn a_worker_comes_and_goes(computer: &Computer, way: &Way) {
    let server = Server::start().await;
    let address = format!("http://{}", computer.address);
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let id = "huxflux.vercel";
    let copy = copied(&server);
    client.post("/v1/plugins", &json!({ "from": copy.path() })).await;
    let secrets =
        json!({ "VERCEL_TOKEN": TOKEN, "VERCEL_TEAM_ID": "team_mine", "VERCEL_PROJECT_ID": PROJECT });
    client.post(&format!("/v1/plugins/{id}"), &json!({ "secrets": secrets })).await;
    install(&client, copy.path(), id).await;
    way.open(&client).await;
    let ready = |all: &Value| {
        let kinds = all["kinds"].as_array().unwrap();
        kinds.iter().any(|kind| kind["name"] == id && kind["problem"].is_null())
    };
    let kinds = until(&client, "/v1/sandboxes", ready).await["kinds"].take();
    let kind = kinds.as_array().unwrap().iter().find(|kind| kind["name"] == id).unwrap();
    assert_eq!(kind["isolation"], "cloud_sandbox");
    assert_eq!(kind["cannot"].as_array().unwrap().len(), 2, "{kind}");

    let new = json!({ "name": "Far", "kind": id, "image": "vercel/sandbox/universal:latest" });
    client.post("/v1/sandboxes", &new).await;
    let connected = |all: &Value| all[0]["connected"] == true;
    let machines = until(&client, "/v1/machines", connected).await;
    let one = only(&client.get("/v1/sandboxes").await.1).clone();
    assert_eq!((&one["machine"], &one["problem"]), (&machines[0]["id"], &json!(null)));
    assert!(one["since_ms"].is_i64() && one["ends_at_ms"].is_i64(), "{one}");
    let code = server.only(|one| one.file("code"));
    assert!(!Path::new(&code).exists(), "it was used");

    let script = server.only(|one| std::fs::read_to_string(one.file("run.sh")).unwrap());
    let hub = script.split('\'').find(|part| part.starts_with("huxflux://hub?")).map(str::to_owned);
    if let Some(hub) = &hub {
        assert_eq!(hub.contains("&pass="), matches!(way, Way::SignIn(_)));
        assert_eq!(knock(hub).await, "");
    }

    let path = format!("/v1/sandboxes/{}", one["id"].as_str().unwrap());
    client.post(&format!("{path}/stop"), &json!({})).await;
    until(&client, "/v1/machines", |all| all[0]["connected"] == false).await;
    until(&client, "/v1/sandboxes", |all| only(all)["is_running"] == false).await;
    client.post(&format!("{path}/start"), &json!({})).await;
    until(&client, "/v1/machines", connected).await;
    server.only(|one| assert_eq!(one.session, 2));

    let url = format!("{address}{path}");
    let token = std::fs::read_to_string(computer.home.path().join("hub/local-token")).unwrap();
    let answer = reqwest::Client::new().delete(url).bearer_auth(token.trim()).send().await.unwrap();
    assert!(answer.status().is_success(), "{answer:?}");
    until(&client, "/v1/sandboxes", |all| all["sandboxes"] == json!([])).await;
    assert!(server.known().sandboxes.is_empty());
    if let (Way::SignIn(_), Some(hub)) = (way, &hub) {
        let ended = async {
            while knock(hub).await != "sign_in_required" {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(SOON, ended).await.expect("its pass ends with it");
    }
}

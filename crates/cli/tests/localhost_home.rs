//! `localhost` through the SDK, for an app that reaches the hub directly. And what all of it costs.
#![cfg(target_os = "linux")]

use std::{sync::Arc, time::Instant};

use futures_util::future::join_all;
use huxflux_sdk::{Chosen, Keys, LocalhostState, LocalhostStatus, PortState, Sdk};
use huxflux_testkit::Port;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::{fs, time::timeout};

use crate::{
    away::pair_with,
    localhost::{BIG, Elsewhere, browser, get, ports, socket, try_get},
    previews::{echoes, until_ended},
    support::{Computer, SOON, until},
};

/// In place of a keychain.
struct NoKeys;

impl Keys for NoKeys {
    fn read(&self) -> huxflux_sdk::Result<Option<Vec<u8>>> {
        Ok(None)
    }

    fn save(&self, _: Vec<u8>) -> huxflux_sdk::Result<()> {
        Ok(())
    }
}

/// An app on this computer, which needs no relay.
pub(crate) async fn app_at_home(computer: &Computer) -> (Sdk, huxflux_sdk::Hub) {
    let folder = computer.home.path();
    let sdk = Sdk::open(folder.join("app"), "laptop".into(), Arc::new(NoKeys)).await.unwrap();
    let token = fs::read_to_string(folder.join("hub/local-token")).await.unwrap();
    let hub = sdk.add_with_token(format!("http://{}", computer.address), token).await.unwrap();
    (sdk, hub)
}

#[tokio::test(flavor = "multi_thread")]
async fn at_home_it_needs_no_relay() {
    let place = Elsewhere::new().await;
    let (_sdk, hub) = app_at_home(&place.computer).await;
    let used = hub.localhost(&place.workspace.to_string(), Chosen::All).unwrap();
    let is_on = |state: &LocalhostState| {
        ports(state).contains(&(place.site, PortState::Forwarded { at: place.site }))
            && ports(state).contains(&(place.api, PortState::Forwarded { at: place.api }))
    };
    let mut state = used.state();
    while !is_on(&state) {
        state = timeout(SOON, used.next(state)).await.unwrap().unwrap();
    }
    assert_eq!(get(place.site, "/who").await, "first");
    assert_eq!(get(place.api, "/big").await.len(), BIG);
    let sent = browser().post(format!("http://localhost:{}/", place.api)).body(vec![1; BIG / 4]);
    assert_eq!(sent.send().await.unwrap().text().await.unwrap(), (BIG / 4).to_string());
    let mut live = socket(place.site).await;
    assert!(echoes(&mut live).await);
    let list = place.client.get("/v1/localhost").await.1;
    let path = format!("/v1/localhost/{}", list[0]["id"].as_str().unwrap());
    let connections = format!("{path}/ports/{}/connections", place.site);
    let refused = place.client.refused(Method::POST, &connections, &json!({})).await;
    assert_eq!(refused, (400, "needs_http2".into()));
    place.client.send(Method::DELETE, &path, &Value::Null).await;
    until_ended(&mut live).await;
    while !matches!(state.status, LocalhostStatus::Off { .. }) {
        state = timeout(SOON, used.next(state)).await.unwrap().unwrap();
    }
    assert!(try_get(place.site, "/").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_lost_its_access_does_not_hear_that_the_workspace_is_gone() {
    let place = Elsewhere::new().await;
    let (_, token, id) = pair_with(&place.client).await;
    let url = format!("http://{}/v1/localhost", place.computer.address);
    let asked = browser().post(url).bearer_auth(token).json(&json!({ "workspace": place.workspace }));
    let mut told = asked.send().await.unwrap().error_for_status().unwrap();
    let mut heard = String::from_utf8(told.chunk().await.unwrap().unwrap().into()).unwrap();
    place.client.send(Method::DELETE, &format!("/v1/clients/{id}"), &Value::Null).await;
    heard += &timeout(SOON, told.text()).await.unwrap().unwrap();
    assert!(heard.contains(r#"{"reason":"closed"}"#), "{heard}");
}

/// `cargo nextest run -p huxflux-cli --run-ignored=only localhost_home::cost`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "only measures"]
async fn cost() {
    let place = Elsewhere::new().await;
    let own = [Port::hold(), Port::hold()].map(|port| port.address.port().to_string());
    let mut direct = tokio::process::Command::new("python3");
    direct.arg(place.folder.join("app.py")).args(&own).arg("first").kill_on_drop(true);
    let _direct = direct.spawn().unwrap();
    while try_get(own[0].parse().unwrap(), "/who").await.is_err() {}
    let mut lines = vec![measure("direct", own[0].parse().unwrap()).await];
    let (used, _) = place.both().await;
    lines.push(measure("through the relay", place.site).await);
    drop(used);
    until(&place.client, "/v1/localhost", |list| *list == json!([])).await;
    let (_sdk, hub) = app_at_home(&place.computer).await;
    let _used = hub.localhost(&place.workspace.to_string(), Chosen::All).unwrap();
    while try_get(place.site, "/who").await.is_err() {}
    lines.push(measure("at home", place.site).await);
    panic!("{}", lines.join("\n"));
}

/// 42 small files, six at a time and each over a new connection, and a big one.
async fn measure(name: &str, port: u16) -> String {
    let (browser, who) = (browser(), format!("http://localhost:{port}/who"));
    let mut times = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        let files = async || {
            for _ in 0..7 {
                browser.get(&who).send().await.unwrap().bytes().await.unwrap();
            }
        };
        join_all((0..6).map(|_| files())).await;
        times.push(start.elapsed());
    }
    times.sort();
    let start = Instant::now();
    assert_eq!(get(port, "/big").await.len(), BIG);
    format!("{name}: a page takes {:?}, {BIG} bytes {:?}", times[10], start.elapsed())
}

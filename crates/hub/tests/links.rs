//! Linking another system, as an app, a browser and that system do it over HTTP.

use huxflux_hub::{Hub, Limits, Settings};
use huxflux_testkit::{Client, OtherSystem};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::sleep;

use crate::support::{SOON, local_client, running};

/// Waits until `look` has something.
async fn soon<T>(look: impl Fn() -> Option<T>) -> T {
    let wait = async {
        loop {
            if let Some(found) = look() {
                return found;
            }
            sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(SOON, wait).await.expect("it should happen")
}

#[tokio::test]
async fn the_other_system_gets_a_key_and_can_end_both_directions_with_it() {
    let folder = TempDir::new().unwrap();
    let other = OtherSystem::start(include_str!("../../links/client.json")).await;
    let settings =
        Settings { home: folder.path().into(), listen: ([127, 0, 0, 1], 0).into(), files: Limits::default() };
    let hub = Hub::open(settings).await.unwrap().with_link_page(other.client_page());
    let hub = running(hub);
    let app = local_client(&hub, &folder).await;

    let new = json!({ "url": other.url, "redirect_uri": "http://127.0.0.1:4242/links" });
    let started = app.post("/v1/links/sign-in", &new).await;
    let back = other.sign_in(started["address"].as_str().unwrap()).await;
    let proposal = app.post("/v1/links/sign-in/finish", &json!({ "address": back })).await;
    assert_eq!(proposal["can_reach_hub"], false, "agents outside aren't let in yet");
    let rights = json!({
        "repositories": [], "machines": [], "harnesses": [],
        "access": { "runs_in": "machine", "level": "full" }, "workers": 1, "tokens": 1,
    });
    let bots = json!([{ "code": "helper", "rights": rights }]);
    app.post("/v1/links", &json!({ "proposal": proposal["id"], "bots": bots })).await;

    let key = soon(|| other.key("helper")).await;
    assert_eq!(other.link().unwrap()["address"], Value::Null);
    let bot = Client::new(&hub.url, Some(key));
    let tasks = async || bot.send(Method::GET, "/a2a/tasks?A2A-Version=1.0", &Value::Null).await.0;
    assert_eq!(tasks().await, StatusCode::OK);
    let all = app.get("/v1/connections").await.1;
    assert_eq!(all[0]["bot"]["system"], "Northwind");
    let picture = format!("/v1/files/{}", all[0]["bot"]["picture"].as_str().unwrap());
    let picture = app.request(Method::GET, &picture).send().await.unwrap();
    assert_eq!(picture.status(), StatusCode::OK);

    let unlinked = json!({ "name": "alone", "rights": rights });
    let alone = app.post("/v1/connections", &unlinked).await["key"].as_str().unwrap().to_owned();
    let refused = Client::new(&hub.url, Some(alone)).send(Method::DELETE, "/a2a/link", &Value::Null).await;
    assert_eq!(refused.0, StatusCode::NOT_FOUND);
    assert_eq!(app.send(Method::DELETE, "/a2a/link", &Value::Null).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(app.get("/v1/links").await.1.as_array().unwrap().len(), 1);

    assert_eq!(bot.send(Method::DELETE, "/a2a/link", &Value::Null).await.0, StatusCode::NO_CONTENT);
    assert_eq!(tasks().await, StatusCode::UNAUTHORIZED);
    assert_eq!(app.get("/v1/links").await.1, json!([]));
    hub.end().await;
}

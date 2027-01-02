use std::time::{Duration, Instant};

use axum::Extension;
use huxflux_kernel::FileHash;
use huxflux_policy::Caller;
use huxflux_testkit::Client;
use huxflux_updates::{Automatic, When, routes};
use huxflux_web::Web;
use reqwest::Method;
use serde_json::json;
use tokio::{net::TcpListener, time::sleep};

use crate::support::World;

async fn client(world: &World) -> Client {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (app, _) = routes().split_for_parts();
    let app = app.layer(Extension(Caller::User)).layer(Extension(world.updates.clone()));
    let app = app.with_state(Web::new(world.hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    Client::new(&url, None)
}

#[tokio::test]
async fn a_client_finds_and_installs_a_version() {
    let mut world = World::new().await;
    let client = client(&world).await;
    client.post("/v1/updates", &json!({ "automatic": "look" })).await;
    assert_eq!(client.get("/v1/updates").await.1["available"], json!(null));
    world.publish("stable", "1.1.0");
    let found: serde_json::Value =
        client.request(Method::POST, "/v1/updates/look").send().await.unwrap().json().await.unwrap();
    assert_eq!(found["data"]["available"]["version"], "1.1.0");
    client.post("/v1/updates/install", &json!({ "version": "1.1.0", "when": "idle" })).await;
    assert_eq!(client.get("/v1/updates").await.1["wanted"], "idle");
    world.pass().await;
    assert_eq!(world.orders(), ["switch 1.1.0"]);
    let events = world.hub.events_about("updates").await;
    assert!(events.len() > 2 && events.iter().all(|kind| kind == "updates.changed"), "{events:?}");
}

#[tokio::test]
async fn a_download_stops_when_the_user_takes_it_back() {
    let mut world = World::with_a_slow_network().await;
    world.change(None, Some(Automatic::Look)).await;
    // So that it can't be packed, and comes in several parts.
    let large: Vec<u8> =
        (0..30_000_u32).flat_map(|part| FileHash::of(&part.to_le_bytes()).to_string().into_bytes()).collect();
    world.releases.publish("stable", "1.1.0", &[("huxflux", b""), ("hux", &large)]);
    world.pass().await;
    world.install("1.1.0", When::Now).await.unwrap();
    let client = client(&world).await;
    let start = Instant::now();
    let take_back = async {
        loop {
            sleep(Duration::from_millis(20)).await;
            let step = client.get("/v1/updates").await.1["step"].clone();
            if step["kind"] == "downloading" && step["done"] != 0 {
                break;
            }
        }
        let before = world.hub.events_about("updates").await.len();
        client.request(Method::DELETE, "/v1/updates/install").send().await.unwrap();
        before
    };
    let passing = &mut world.service;
    let (passed, before) = tokio::join!(passing.pass(), take_back);
    passed.unwrap();
    assert!(start.elapsed() < Duration::from_secs(3), "it didn't wait for the rest");
    world.pass().await;
    assert_eq!(client.get("/v1/updates").await.1["step"], json!(null));
    assert!(world.told().await >= before + 2, "clients hear that it was taken back, and that it stopped");
    assert_eq!(world.orders(), [""; 0]);
}

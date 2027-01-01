use axum::Extension;
use huxflux_policy::Caller;
use huxflux_testkit::Client;
use huxflux_updates::routes;
use huxflux_web::Web;
use reqwest::Method;
use serde_json::json;
use tokio::net::TcpListener;

use crate::support::World;

#[tokio::test]
async fn a_client_finds_and_installs_a_version() {
    let mut world = World::new().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (app, _) = routes().split_for_parts();
    let app = app.layer(Extension(Caller::User)).layer(Extension(world.updates.clone()));
    let app = app.with_state(Web::new(world.hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let client = Client::new(&url, None);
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

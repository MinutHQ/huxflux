use axum::Extension;
use huxflux_plugins::routes;
use huxflux_policy::Caller;
use huxflux_testkit::Client;
use huxflux_web::Web;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::support::{Running, about, agent};

async fn client(running: &Running, caller: Caller) -> Client {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (app, _) = routes().split_for_parts();
    let app = app.layer(Extension(caller)).layer(Extension(running.plugins.clone()));
    let app = app.with_state(Web::new(running.hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    Client::new(&url, None)
}

#[tokio::test]
async fn a_plugin_is_added_approved_changed_and_removed() {
    let running = Running::start();
    let client = client(&running, Caller::User).await;
    let folder = running.folder("a", &about("a", "\"example.com\"", &["a_echo"], ""));
    let added = client.post("/v1/plugins", &json!({ "from": folder })).await;
    assert_eq!(added, json!({ "id": "acme.a" }));
    let (_, plugins) = client.get("/v1/plugins").await;
    let waiting = &plugins[0]["waiting"];
    assert_eq!(waiting["network"], json!(["example.com"]));

    client.post("/v1/plugins/acme.a/approve", &json!({ "copy": waiting["copy"] })).await;
    running.until("acme.a", |plugin| plugin.is_running).await;
    client.post("/v1/plugins/acme.a", &json!({ "on": false })).await;
    let refused = client.refused(Method::DELETE, "/v1/plugins/acme.a/waiting", &Value::Null).await;
    assert_eq!(refused, (409, "nothing_waits".into()));
    let (status, _) = client.send(Method::DELETE, "/v1/plugins/acme.a", &Value::Null).await;
    assert_eq!((status.as_u16(), client.get("/v1/plugins").await.1), (204, json!([])));
}

#[tokio::test]
async fn an_agent_does_not_even_learn_whether_a_folder_exists() {
    let running = Running::start();
    let client = client(&running, agent()).await;
    for from in ["/etc", "/nothing"] {
        let refused = client.refused(Method::POST, "/v1/plugins", &json!({ "from": from })).await;
        assert_eq!(refused, (403, "user_only".into()));
    }
}

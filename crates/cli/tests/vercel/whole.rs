//! All of it together: the real hub, the plugin with its real limits, and a real runner in the sandbox.

use std::path::Path;

use serde_json::{Value, json};

use super::server::{PROJECT, Server, TOKEN};
use crate::remote::relay;
use crate::support::{Computer, install, until, write_settings};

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
    a_worker_comes_and_goes(&computer, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_reaches_a_hub_at_home_through_its_relay() {
    let ((_relay, url), computer) = (relay().await, Computer::new().await);
    a_worker_comes_and_goes(&computer, Some(&url)).await;
}

async fn a_worker_comes_and_goes(computer: &Computer, relay: Option<&str>) {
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
    if let Some(relay) = relay {
        let problem = |all: &Value| all["kinds"][1]["problem"].as_str().unwrap_or_default().contains("relay");
        until(&client, "/v1/sandboxes", problem).await;
        assert!(computer.command(&["remote", relay]).status().await.unwrap().success());
    }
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
}

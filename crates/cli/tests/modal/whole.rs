//! All of it together: the real hub, the plugin with its packages and its real limits, and a real runner.

use serde_json::json;

use super::{Server, folder};
use crate::support::{Computer, install, until, write_settings};

const PLUGIN: &str = "huxflux.modal";

/// The example, but it asks the server on this computer.
async fn copied(server: &Server) -> tempfile::TempDir {
    let copy = tempfile::tempdir().unwrap();
    let from = folder().join(".");
    let done =
        tokio::process::Command::new("cp").arg("-R").arg(from).arg(copy.path()).status().await.unwrap();
    assert!(done.success());
    let manifest = copy.path().join("plugin.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let text = text
        .replace("\"main.ts\"]", &format!("\"main.ts\", {:?}]", server.address))
        .replace("\"api.modal.com\"", &format!("{:?}", server.address.trim_start_matches("http://")));
    std::fs::write(manifest, text).unwrap();
    copy
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the plugin's packages"]
async fn a_worker_connects_from_an_image_with_its_programs_and_nothing_is_left_after_it() {
    let (server, computer) = (Server::start().await, Computer::new().await);
    server.image("mine_1", &[]);
    for (name, program) in [("huxflux", env!("CARGO_BIN_EXE_huxflux")), ("hux", env!("CARGO_BIN_EXE_hux"))] {
        std::os::unix::fs::symlink(program, server.images.path().join("mine_1").join(name)).unwrap();
    }
    let address = format!("http://{}", computer.address);
    write_settings(computer.home.path(), &json!({ "address": address })).await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let copy = copied(&server).await;
    client.post("/v1/plugins", &json!({ "from": copy.path() })).await;
    let secrets = json!({ "MODAL_TOKEN_ID": "ak-mine", "MODAL_TOKEN_SECRET": "as-secret" });
    client.post(&format!("/v1/plugins/{PLUGIN}"), &json!({ "secrets": secrets })).await;
    install(&client, copy.path(), PLUGIN).await;
    until(&client, "/v1/sandboxes", |all| {
        let mut kinds = all["kinds"].as_array().unwrap().iter();
        kinds.any(|kind| kind["name"] == PLUGIN && kind["problem"].is_null())
    })
    .await;

    let made =
        client.post("/v1/sandboxes", &json!({ "name": "Far", "kind": PLUGIN, "image": "mine:1" })).await;
    until(&client, "/v1/machines", |all| all[0]["connected"] == true).await;
    let work = std::path::PathBuf::from(server.sandboxes().await[0]["home"].as_str().unwrap()).join("work");
    std::fs::write(&work, "unfinished").unwrap();
    let path = format!("/v1/sandboxes/{}", made["id"].as_str().unwrap());
    client.post(&format!("{path}/stop"), &json!({})).await;
    until(&client, "/v1/machines", |all| all[0]["connected"] == false).await;
    until(&client, "/v1/sandboxes", |all| all["sandboxes"][0]["is_running"] == false).await;
    client.post(&format!("{path}/start"), &json!({})).await;
    until(&client, "/v1/machines", |all| all[0]["connected"] == true).await;
    assert_eq!(std::fs::read_to_string(&work).unwrap(), "unfinished");
    let all = server.sandboxes().await;
    assert_eq!(all.len(), 2);
    assert!(all[0]["code"].is_i64() && all[1]["code"].is_null());

    let token = std::fs::read_to_string(computer.home.path().join("hub/local-token")).unwrap();
    let request = reqwest::Client::new().delete(format!("{address}{path}")).bearer_auth(token.trim());
    assert!(request.send().await.unwrap().status().is_success());
    until(&client, "/v1/sandboxes", |all| all["sandboxes"] == json!([])).await;
    assert!(server.sandboxes().await.iter().all(|one| one["code"].is_i64()), "nothing costs money any more");
    let left = server.state().await["left"].clone();
    assert!(left.as_object().unwrap().values().all(|image| image["isThere"] == false), "{left}");
}

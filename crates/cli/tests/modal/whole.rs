//! All of it together: the real hub, the plugin with its packages and its real limits, and a real runner.

use std::path::PathBuf;

use huxflux_testkit::{Client, fake_agent};
use serde_json::{Value, json};

use super::{Server, folder};
use crate::support::{Computer, agent, install, say, transcript, until, write_settings};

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

struct Place {
    client: Client,
    server: Server,
    computer: Computer,
    _hub: tokio::process::Child,
    _copy: tempfile::TempDir,
}

impl Place {
    /// The hub with the plugin, ready to make sandboxes.
    async fn new() -> Self {
        let (server, computer) = (Server::start().await, Computer::new().await);
        server.image("mine_1", &[]);
        for (name, program) in
            [("huxflux", env!("CARGO_BIN_EXE_huxflux")), ("hux", env!("CARGO_BIN_EXE_hux"))]
        {
            std::os::unix::fs::symlink(program, server.images.path().join("mine_1").join(name)).unwrap();
        }
        let address = format!("http://{}", computer.address);
        write_settings(computer.home.path(), &json!({ "address": address })).await;
        let hub = computer.start(&["hub"]).await;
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
        Self { client, server, computer, _hub: hub, _copy: copy }
    }

    async fn sandbox(&self) -> String {
        let new = json!({ "name": "Far", "kind": PLUGIN, "image": "mine:1" });
        let made = self.client.post("/v1/sandboxes", &new).await;
        until(&self.client, "/v1/machines", |all| all[0]["connected"] == true).await;
        format!("/v1/sandboxes/{}", made["id"].as_str().unwrap())
    }

    async fn stop(&self, path: &str) {
        self.client.post(&format!("{path}/stop"), &json!({})).await;
        until(&self.client, "/v1/machines", |all| all[0]["connected"] == false).await;
        until(&self.client, "/v1/sandboxes", |all| all["sandboxes"][0]["is_running"] == false).await;
    }

    async fn start(&self, path: &str) {
        self.client.post(&format!("{path}/start"), &json!({})).await;
        until(&self.client, "/v1/machines", |all| all[0]["connected"] == true).await;
    }

    async fn home(&self, at: usize) -> PathBuf {
        self.server.sandboxes().await[at]["home"].as_str().unwrap().into()
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the plugin's packages"]
async fn a_worker_connects_from_an_image_with_its_programs_and_nothing_is_left_after_it() {
    let place = Place::new().await;
    let (client, server) = (&place.client, &place.server);
    let path = place.sandbox().await;
    let work = place.home(0).await.join("work");
    std::fs::write(&work, "unfinished").unwrap();
    place.stop(&path).await;
    place.start(&path).await;
    assert_eq!(std::fs::read_to_string(&work).unwrap(), "unfinished");
    let all = server.sandboxes().await;
    assert_eq!(all.len(), 2);
    assert!(all[0]["code"].is_i64() && all[1]["code"].is_null());

    let token = std::fs::read_to_string(place.computer.home.path().join("hub/local-token")).unwrap();
    let request = reqwest::Client::new()
        .delete(format!("http://{}{path}", place.computer.address))
        .bearer_auth(token.trim());
    assert!(request.send().await.unwrap().status().is_success());
    until(client, "/v1/sandboxes", |all| all["sandboxes"] == json!([])).await;
    assert!(server.sandboxes().await.iter().all(|one| one["code"].is_i64()), "nothing costs money any more");
    let left = server.state().await["left"].clone();
    assert!(left.as_object().unwrap().values().all(|image| image["isThere"] == false), "{left}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the plugin's packages"]
async fn after_a_failed_snapshot_its_agent_goes_on_with_what_the_hub_has() {
    let place = Place::new().await;
    let client = &place.client;
    let path = place.sandbox().await;
    let fake = json!({
        "name": "fake", "title": "Fake", "arguments": fake_agent::ARGUMENTS, "needs": {},
        "program": std::env::current_exe().unwrap(), "environment": { fake_agent::SWITCH: "" },
    });
    write_settings(&place.home(0).await.join(".huxflux"), &json!({ "harnesses": [fake] })).await;
    client
        .post(
            "/v1/access",
            &json!({ "scope": "default", "access": { "runs_in": "cloud_sandbox", "level": "limited" } }),
        )
        .await;
    place.stop(&path).await;
    place.start(&path).await;
    let machine = client.get("/v1/machines").await.1[0]["id"].as_str().unwrap().to_owned();
    let agent = agent(client, &machine).await;
    let entries = format!("/v1/agents/{agent}/transcript");
    let text = |entries: &Value| entries[0]["content"]["text"].as_str().unwrap_or_default().to_owned();
    let mut start = 1;
    for (content, loses, before) in [("older", 0, ""), ("newer", 1, "older"), ("last", 0, "newer")] {
        let steps = format!("shell cat a.txt; echo {content} > a.txt\nbefore\nsay wrote {content}");
        say(client, &agent, &steps).await;
        until(client, &entries, |entries| {
            entries[0]["kind"] == "text" && text(entries).ends_with(&format!("wrote {content}"))
        })
        .await;
        let said = transcript(client, &agent).await;
        assert!(said.iter().any(|(_, text)| text.contains(&format!("{before}\n[0]"))), "{before}: {said:?}");
        place.server.change(json!({ "loses": loses })).await;
        place.stop(&path).await;
        let told = client.get("/v1/sandboxes").await.1["sandboxes"][0]["at_risk"].take();
        assert!(loses == 0 || told.as_str().unwrap().contains("are lost"), "{told}");
        place.start(&path).await;
        start += 1;
        assert!(place.home(start).await.join(".huxflux/settings.json").exists());
    }
    let said = transcript(client, &agent).await;
    assert!(said.iter().any(|(_, text)| text.contains("wrote older\n\n")), "{said:?}");
}

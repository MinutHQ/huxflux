//! All of it together: the real hub, the plugin with its real limits, and a real runner in the sandbox.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use huxflux_testkit::{Browser, Client};
use huxflux_tunnel::{App, Identity, WayToHub};
use serde_json::{Value, json};

use super::server::{PROJECT, Server, TOKEN};
use crate::remote::{relay, relay_with_sign_in};
use crate::support::{Computer, SOON, install, until, write_settings};

/// The example, but it asks the server on this computer.
fn copied(server: &Server, keeps_files: bool) -> tempfile::TempDir {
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
        .replace("api.vercel.com", host)
        .replace(", \"kept_files\"", if keeps_files { ", \"kept_files\"" } else { "" });
    std::fs::write(manifest, text).unwrap();
    copy
}

/// A folder with the programs as users get them. Packing and sending all of a debug build takes most of a test.
fn small_programs() -> PathBuf {
    let built = Path::new(env!("CARGO_BIN_EXE_huxflux")).parent().unwrap();
    let folder = built.join("small");
    std::fs::create_dir_all(&folder).unwrap();
    let written = |file: &Path| std::fs::metadata(file).and_then(|about| about.modified());
    for name in ["huxflux", "hux"] {
        let (from, to) = (built.join(name), folder.join(name));
        if written(&to).is_ok_and(|to| to > written(&from).unwrap()) {
            continue;
        }
        // Other tests may do the same at this moment, and each must find a whole program.
        let making = tempfile::tempdir_in(&folder).unwrap();
        let copy = making.path().join(name);
        #[expect(clippy::disallowed_methods, reason = "only the first test does it")]
        let done = Command::new("strip").arg("-o").args([&copy, &from]).status();
        assert!(done.unwrap().success());
        std::fs::rename(copy, to).unwrap();
    }
    folder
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
    let (_kept, url) = relay_with_sign_in().await;
    let computer = Computer::new().await;
    a_worker_comes_and_goes(&computer, &Way::SignIn(url)).await;
}

/// How the sandbox reaches the hub.
pub(super) enum Way {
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

/// The hub with the plugin, ready to make sandboxes.
pub(super) struct Cloud {
    pub(super) server: Server,
    pub(super) client: Client,
    _hub: tokio::process::Child,
    _copy: tempfile::TempDir,
}

pub(super) const PLUGIN: &str = "huxflux.vercel";

impl Cloud {
    pub(super) async fn new(computer: &Computer, way: &Way) -> Self {
        Self::with(computer, way, true).await
    }

    /// Like a service that has nothing left of a sandbox after it stopped.
    pub(super) async fn forgetful(computer: &Computer) -> Self {
        Self::with(computer, &Way::Direct, false).await
    }

    async fn with(computer: &Computer, way: &Way, keeps_files: bool) -> Self {
        let server = Server::start().await;
        let settings = std::fs::read_to_string(computer.home.path().join("settings.json")).unwrap();
        let mut settings: Value = serde_json::from_str(&settings).unwrap();
        settings["linux_programs"] = json!(small_programs());
        write_settings(computer.home.path(), &settings).await;
        let hub = computer.start(&["hub"]).await;
        let client = computer.client().await;
        let copy = copied(&server, keeps_files);
        client.post("/v1/plugins", &json!({ "from": copy.path() })).await;
        let secrets =
            json!({ "VERCEL_TOKEN": TOKEN, "VERCEL_TEAM_ID": "team_mine", "VERCEL_PROJECT_ID": PROJECT });
        client.post(&format!("/v1/plugins/{PLUGIN}"), &json!({ "secrets": secrets })).await;
        install(&client, copy.path(), PLUGIN).await;
        way.open(&client).await;
        let ready = |all: &Value| {
            let kinds = all["kinds"].as_array().unwrap();
            kinds.iter().any(|kind| kind["name"] == PLUGIN && kind["problem"].is_null())
        };
        until(&client, "/v1/sandboxes", ready).await;
        Self { server, client, _hub: hub, _copy: copy }
    }

    /// Returns where the sandbox is in the API, and its machine.
    pub(super) async fn sandbox(&self) -> (String, String) {
        let new = json!({ "name": "Far", "kind": PLUGIN, "image": "vercel/sandbox/universal:latest" });
        let made = self.client.post("/v1/sandboxes", &new).await;
        until(&self.client, "/v1/machines", connected).await;
        let one = only(&self.client.get("/v1/sandboxes").await.1).clone();
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        (format!("/v1/sandboxes/{}", text(&made["id"])), text(&one["machine"]))
    }

    pub(super) async fn stop(&self, path: &str) {
        self.client.post(&format!("{path}/stop"), &json!({})).await;
        until(&self.client, "/v1/machines", |all| all[0]["connected"] == false).await;
        until(&self.client, "/v1/sandboxes", |all| only(all)["is_running"] == false).await;
    }

    pub(super) async fn start(&self, path: &str) {
        self.client.post(&format!("{path}/start"), &json!({})).await;
        until(&self.client, "/v1/machines", connected).await;
    }

    /// Returns once nothing of it is left.
    pub(super) async fn delete(&self, computer: &Computer, path: &str) {
        let token = std::fs::read_to_string(computer.home.path().join("hub/local-token")).unwrap();
        let request = reqwest::Client::new().delete(format!("http://{}{path}", computer.address));
        let answer = request.bearer_auth(token.trim()).send().await.unwrap();
        assert!(answer.status().is_success(), "{answer:?}");
        until(&self.client, "/v1/sandboxes", |all| all["sandboxes"] == json!([])).await;
        assert!(self.server.known().sandboxes.is_empty());
    }
}

fn connected(machines: &Value) -> bool {
    machines[0]["connected"] == true
}

async fn a_worker_comes_and_goes(computer: &Computer, way: &Way) {
    let cloud = Cloud::new(computer, way).await;
    let (client, server) = (&cloud.client, &cloud.server);
    let kinds = client.get("/v1/sandboxes").await.1["kinds"].take();
    let kind = kinds.as_array().unwrap().iter().find(|kind| kind["name"] == PLUGIN).unwrap();
    assert_eq!(kind["isolation"], "cloud_sandbox");
    assert_eq!(kind["cannot"].as_array().unwrap().len(), 2, "{kind}");

    let (path, _) = cloud.sandbox().await;
    let one = only(&client.get("/v1/sandboxes").await.1).clone();
    assert_eq!(one["problem"], json!(null));
    assert!(one["since_ms"].is_i64() && one["ends_at_ms"].is_i64(), "{one}");
    let code = server.only(|one| one.file("code"));
    assert!(!Path::new(&code).exists(), "it was used");

    let script = server.only(|one| std::fs::read_to_string(one.file("run.sh")).unwrap());
    let hub = script.split('\'').find(|part| part.starts_with("huxflux://hub?")).map(str::to_owned);
    if let Some(hub) = &hub {
        assert_eq!(hub.contains("&pass="), matches!(way, Way::SignIn(_)));
        assert_eq!(knock(hub).await, "");
    }

    cloud.stop(&path).await;
    cloud.start(&path).await;
    server.only(|one| assert_eq!(one.session, 2));
    cloud.delete(computer, &path).await;
    if let (Way::SignIn(_), Some(hub)) = (way, &hub) {
        let ended = async {
            while knock(hub).await != "sign_in_required" {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(SOON, ended).await.expect("its pass ends with it");
    }
}

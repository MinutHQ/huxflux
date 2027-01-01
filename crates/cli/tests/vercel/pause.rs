//! A sandbox in which nothing happens is stopped with its files, and starts again by itself for the next message.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use huxflux_testkit::{Client, fake_agent};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use super::whole::{Cloud, Way};
use crate::support::{Computer, SOON, agent, say, transcript, until, write_settings};

fn only(all: &Value) -> &Value {
    &all["sandboxes"][0]
}

/// People can't choose less than ten minutes, which is too long for a test.
async fn pause_at_once(computer: &Computer, cloud: &Cloud, name: &str) {
    let path = computer.home.path().join("hub/hub.db");
    let database = rusqlite::Connection::open(path).unwrap();
    database.busy_timeout(SOON).unwrap();
    assert_eq!(database.execute("UPDATE sandboxes SET pause_minutes = 0", []).unwrap(), 1);
    drop(database);
    let is_paused = |all: &Value| only(all)["stage"] == "paused" && only(all)["is_running"] == false;
    let mut count = 0;
    let other = cloud.client.post("/v1/profiles", &json!({ "name": name, "network": "nothing" })).await;
    let other = other["id"].as_str().unwrap();
    let pausing = async {
        while !is_paused(&cloud.client.get("/v1/sandboxes").await.1) {
            // The hub looks at its sandboxes after a profile changed.
            if count % 20 == 0 {
                let changed = json!({ "name": format!("{name} {count}"), "network": "nothing" });
                let answer = cloud.client.send(Method::PUT, &format!("/v1/profiles/{other}"), &changed).await;
                assert_eq!(answer.0, 204);
            }
            count += 1;
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(SOON, pausing).await.unwrap();
}

async fn pause_after_ten(client: &Client, path: &str) {
    let (status, _) = client.send(Method::PUT, &format!("{path}/pause"), &json!({ "minutes": 10 })).await;
    assert_eq!(status, 204);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_and_the_user_wake_it_and_its_files_are_there() {
    let computer = Computer::new().await;
    let settings = std::fs::read_to_string(computer.home.path().join("settings.json")).unwrap();
    let mut settings: Value = serde_json::from_str(&settings).unwrap();
    settings["address"] = format!("http://{}", computer.address).into();
    write_settings(computer.home.path(), &settings).await;
    let cloud = Cloud::new(&computer, &Way::Direct).await;
    let client = &cloud.client;
    let (path, machine) = cloud.sandbox().await;
    cloud.stop(&path).await;
    let home = cloud.server.only(|one| one.folder.path().to_owned());
    let fake = json!({
        "name": "fake", "title": "Fake", "arguments": fake_agent::ARGUMENTS, "needs": {},
        "program": std::env::current_exe().unwrap(), "environment": { fake_agent::SWITCH: "" },
    });
    write_settings(&home.join(".huxflux"), &json!({ "harnesses": [fake] })).await;
    cloud.start(&path).await;
    let access = json!({ "scope": "default", "access": { "runs_in": "cloud_sandbox", "level": "limited" } });
    client.post("/v1/access", &access).await;
    let agent = agent(client, &machine).await;
    let entries = format!("/v1/agents/{agent}/transcript");
    let text = |entries: &Value| entries[0]["content"]["text"].as_str().unwrap_or_default().to_owned();
    // The runner keeps the program of an idle agent for ten minutes, but not one that is gone.
    say(client, &agent, "shell echo kept > a.txt\nsay bye\ncrash").await;
    until(client, &entries, |entries| text(entries).contains("bye")).await;

    pause_at_once(&computer, &cloud, "First").await;
    cloud.server.only(|one| assert_eq!(one.status, "stopped"));
    pause_after_ten(client, &path).await;
    say(client, &agent, "shell cat a.txt").await;
    until(client, "/v1/sandboxes", |all| only(all)["stage"] == "waking").await;
    until(client, "/v1/sandboxes", |all| only(all)["stage"] == "usual").await;
    until(client, &entries, |entries| text(entries).contains("kept")).await;
    let said = transcript(client, &agent).await;
    assert_eq!(said.iter().filter(|(_, text)| text.contains("kept\n[0]")).count(), 1, "{said:?}");

    say(client, &agent, "say again\ncrash").await;
    until(client, &entries, |entries| text(entries).contains("again")).await;
    pause_at_once(&computer, &cloud, "Second").await;
    pause_after_ten(client, &path).await;
    let workspace = client.get("/v1/workspaces").await.1[0]["id"].as_str().unwrap().to_owned();
    let terminals = format!("/v1/workspaces/{workspace}/terminals");
    assert_eq!(
        client.refused(Method::GET, &terminals, &Value::Null).await.1,
        "machine_not_connected",
        "only looking wakes nothing"
    );
    assert_eq!(only(&client.get("/v1/sandboxes").await.1)["stage"], "paused");
    let file = format!("/v1/workspaces/{workspace}/file?path=a.txt");
    assert_eq!(client.refused(Method::GET, &file, &Value::Null).await.1, "sandbox_waking");
    until(client, "/v1/sandboxes", |all| only(all)["stage"] == "usual").await;
    assert_eq!(client.send(Method::GET, &file, &Value::Null).await.1["text"], "kept\n");
    cloud.delete(&computer, &path).await;
}

/// Everything but what the image would have.
fn empty(home: &Path) {
    for one in std::fs::read_dir(home).unwrap().chain(std::fs::read_dir(home.join(".huxflux")).unwrap()) {
        let path = one.unwrap().path();
        if path.ends_with(".huxflux") || path.ends_with("settings.json") {
            continue;
        }
        if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }.unwrap();
    }
}

/// At a service that keeps no files, with an agent that left some.
struct Forgetful {
    computer: Computer,
    cloud: Cloud,
    path: String,
    home: PathBuf,
    agent: String,
}

impl Forgetful {
    async fn new() -> Self {
        let computer = Computer::new().await;
        let settings = std::fs::read_to_string(computer.home.path().join("settings.json")).unwrap();
        let mut settings: Value = serde_json::from_str(&settings).unwrap();
        settings["address"] = format!("http://{}", computer.address).into();
        write_settings(computer.home.path(), &settings).await;
        let cloud = Cloud::forgetful(&computer).await;
        let client = &cloud.client;
        let (path, machine) = cloud.sandbox().await;
        let home = cloud.server.only(|one| one.folder.path().to_owned());
        let fake = json!({
            "name": "fake", "title": "Fake", "arguments": fake_agent::ARGUMENTS, "needs": {},
            "program": std::env::current_exe().unwrap(), "environment": { fake_agent::SWITCH: "" },
        });
        write_settings(&home.join(".huxflux"), &json!({ "harnesses": [fake] })).await;
        cloud.stop(&path).await;
        cloud.start(&path).await;
        client
            .post(
                "/v1/access",
                &json!({ "scope": "default", "access": { "runs_in": "cloud_sandbox", "level": "limited" } }),
            )
            .await;
        let agent = agent(client, &machine).await;
        let entries = format!("/v1/agents/{agent}/transcript");
        let text = |entries: &Value| entries[0]["content"]["text"].as_str().unwrap_or_default().to_owned();
        say(client, &agent, "shell echo kept > a.txt\nsay bye\ncrash").await;
        until(client, &entries, |entries| text(entries).contains("bye")).await;
        Self { computer, cloud, path, home, agent }
    }

    /// Pauses it, and nothing of it is left.
    async fn pause(&self) {
        pause_at_once(&self.computer, &self.cloud, "Other").await;
        empty(&self.home);
        pause_after_ten(&self.cloud.client, &self.path).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_kept_files_its_work_comes_back_from_the_hub() {
    let place = Forgetful::new().await;
    let (client, agent) = (&place.cloud.client, &place.agent);
    place.pause().await;
    say(client, agent, "shell cat a.txt\nbefore\nsay all").await;
    until(client, &format!("/v1/agents/{agent}/transcript"), |entries| {
        entries[0]["kind"] == "text"
            && entries[0]["content"]["text"].as_str().unwrap_or_default().ends_with("all")
    })
    .await;
    let said = transcript(client, agent).await;
    assert_eq!(said.iter().filter(|(_, text)| text.contains("kept\n[0]")).count(), 1, "{said:?}");
    assert!(said.iter().any(|(_, text)| text.contains("Agent:\n[0]bye")), "{said:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_kept_files_the_user_opens_a_file_as_before() {
    let place = Forgetful::new().await;
    let client = &place.cloud.client;
    place.pause().await;
    let workspace = client.get("/v1/workspaces").await.1[0]["id"].as_str().unwrap().to_owned();
    let file = format!("/v1/workspaces/{workspace}/file?path=a.txt");
    assert_eq!(client.refused(Method::GET, &file, &Value::Null).await.1, "sandbox_waking");
    let ready = |all: &Value| all[0]["state"] == "ready";
    until(client, "/v1/workspaces", ready).await;
    assert_eq!(client.send(Method::GET, &file, &Value::Null).await.1["text"], "kept\n");
}

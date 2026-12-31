//! An agent works on a repository of a Git server, far away from the hub, and its unfinished work isn't lost.

use std::path::Path;

use huxflux_testkit::{Port, fake_agent};
use reqwest::Method;
use serde_json::{Value, json};

use super::whole::{Cloud, Way};
use crate::support::{Computer, git, say, transcript, until, write_settings};

/// As people would write it. Only the machine in the sandbox finds the server on this computer behind it.
const REPOSITORY: &str = "https://git.example/team/site.git";

struct GitServer {
    top: tempfile::TempDir,
    port: Port,
    _daemon: tokio::process::Child,
}

impl GitServer {
    async fn start() -> Self {
        let (top, port) = (tempfile::tempdir().unwrap(), Port::hold());
        let work = top.path().join("work");
        std::fs::create_dir(&work).unwrap();
        std::fs::write(work.join("a.txt"), "from the server\n").unwrap();
        git(&work, &["init", "--quiet", "--initial-branch", "main"]).await;
        git(&work, &["add", "."]).await;
        git(&work, &["commit", "--quiet", "--message", "first"]).await;
        let site = top.path().join("team/site.git");
        git(top.path(), &["clone", "--quiet", "--bare", "work", site.to_str().unwrap()]).await;
        // Not through `git`, which would leave it behind when it is killed.
        let programs = git(top.path(), &["--exec-path"]).await;
        let mut daemon = tokio::process::Command::new(Path::new(programs.trim()).join("git-daemon"));
        daemon.args(["--listen=127.0.0.1", "--reuseaddr", "--export-all"]);
        daemon.args(["--enable=receive-pack", &format!("--port={}", port.address.port())]);
        let daemon = daemon.arg(format!("--base-path={}", top.path().display()));
        let daemon = daemon.arg(top.path()).kill_on_drop(true).spawn().unwrap();
        Self { top, port, _daemon: daemon }
    }

    async fn ask(&self, arguments: &[&str]) -> String {
        git(&self.top.path().join("team/site.git"), arguments).await
    }

    /// Puts the fake agent into a sandbox, and shows its Git where the server is.
    async fn prepare(&self, home: &Path) {
        let fake = json!({
            "name": "fake", "title": "Fake", "arguments": fake_agent::ARGUMENTS, "needs": {},
            "program": std::env::current_exe().unwrap(), "environment": { fake_agent::SWITCH: "" },
        });
        write_settings(&home.join(".huxflux"), &json!({ "harnesses": [fake] })).await;
        let place = format!("[url \"git://{}/\"]\n\tinsteadOf = https://git.example/\n", self.port.address);
        std::fs::write(home.join(".gitconfig"), place).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_works_in_a_sandbox_and_what_it_left_can_be_saved_before_a_delete() {
    let (computer, server) = (Computer::new().await, GitServer::start().await);
    let address = format!("http://{}", computer.address);
    let settings = std::fs::read_to_string(computer.home.path().join("settings.json")).unwrap();
    let mut settings: Value = serde_json::from_str(&settings).unwrap();
    settings["address"] = address.into();
    write_settings(computer.home.path(), &settings).await;
    let cloud = Cloud::new(&computer, &Way::Direct).await;
    let client = &cloud.client;
    let (path, machine) = cloud.sandbox().await;
    cloud.stop(&path).await;
    let home = cloud.server.only(|one| one.folder.path().to_owned());
    server.prepare(&home).await;
    cloud.start(&path).await;

    let access = json!({ "scope": "default", "access": { "isolation": "cloud_sandbox" } });
    client.post("/v1/access", &access).await;
    let repository = client.post("/v1/repositories", &json!({ "name": "site", "url": REPOSITORY })).await;
    let new =
        json!({ "name": "worker", "harness": "fake", "machine": machine, "repository": repository["id"] });
    let agent = client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    say(client, &agent, "shell cat a.txt; echo unfinished > b.txt\nsay the end").await;
    let done = |entries: &Value| {
        let text = entries[0]["content"]["text"].as_str().unwrap_or_default();
        entries[0]["kind"] == "text" && text.ends_with("the end")
    };
    until(client, &format!("/v1/agents/{agent}/transcript"), done).await;
    let said = transcript(client, &agent).await;
    assert!(said.iter().any(|(_, text)| text.contains("from the server")), "{said:?}");
    let workspaces = client.get("/v1/workspaces").await.1;
    let folder = workspaces[0]["folder"].as_str().unwrap();
    assert!(Path::new(folder).starts_with(home.canonicalize().unwrap()), "{folder}");
    assert_eq!(server.ask(&["branch", "--format=%(refname:short)"]).await, "main\n");

    let at = format!("/v1/workspaces/{}", workspaces[0]["id"].as_str().unwrap());
    let unsaved = client.send(Method::GET, &format!("{at}/unsaved"), &json!({})).await.1;
    assert_eq!(unsaved, json!({ "has_work": true, "left_out": [] }), "to show it before the delete");
    let choice = json!({ "on_delete": true, "on_loss": true });
    client.send(Method::PUT, "/v1/sandboxes/saving", &choice).await;
    cloud.delete(&computer, &path).await;
    assert!(!home.exists());
    let saved = client.get(&format!("{at}/work")).await.1["saved"][0].take();
    assert!(saved["expires_at_ms"].as_i64() > saved["at_ms"].as_i64(), "{saved}");
    let file = format!("/v1/files/{}", saved["file"]["hash"].as_str().unwrap());
    let answer = client.request(Method::GET, &file).send().await.unwrap();
    let bundle = server.top.path().join("work.bundle");
    std::fs::write(&bundle, answer.error_for_status().unwrap().bytes().await.unwrap()).unwrap();
    let line = format!("huxflux/saved/{}", saved["pieces"][0].as_str().unwrap().split_at(16).0);
    server.ask(&["fetch", "--quiet", bundle.to_str().unwrap(), &format!("{line}:mine")]).await;
    assert_eq!(server.ask(&["show", "mine:b.txt"]).await, "unfinished\n");
}

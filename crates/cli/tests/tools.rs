//! An agent that uses a tool of the hub: a real runner process, a real agent program and only HTTP in between.
#![cfg(target_os = "linux")]

use std::{fs, path::Path, process::Stdio, sync::Mutex};

use crate::support::{Computer, agent, machine, say, transcript, until};
use huxflux_hub::{Hub, Limits, Settings};
use huxflux_testkit::{Client, Knock};
use huxflux_tools::Role;
use reqwest::Method;
use serde_json::{Value, json};

async fn until_said(client: &Client, agent: &str, text: &str) {
    let path = format!("/v1/agents/{agent}/transcript");
    until(client, &path, |entries| {
        let text_of = |entry: &Value| {
            entry["kind"] == "text" && entry["content"]["text"].as_str().unwrap().contains(text)
        };
        entries.as_array().unwrap().iter().any(text_of)
    })
    .await;
}

/// Every file below `folder` that contains the text.
fn files_with(folder: &Path, text: &str, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_with(&path, text, found);
        } else if contains(&fs::read(&path).unwrap_or_default(), text) {
            found.push(path.display().to_string());
        }
    }
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|part| part == text.as_bytes())
}

/// What any user of the machine can see about its programs, and what each program's children inherit.
fn processes_with(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for process in fs::read_dir("/proc").unwrap().filter_map(Result::ok) {
        for file in ["cmdline", "environ"] {
            let path = process.path().join(file);
            if contains(&fs::read(&path).unwrap_or_default(), text) {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_uses_a_tool_once_the_user_allows_it() {
    let computer = Computer::new().await;
    let home = computer.home.path();
    let log = fs::File::create(home.join("hub.log")).unwrap();
    tracing_subscriber::fmt().with_env_filter("trace").with_writer(Mutex::new(log)).init();
    let settings = Settings { home: home.join("hub"), listen: computer.address, files: Limits::default() };
    let hub = Hub::open(settings).await.unwrap();
    let hub = hub.with_tools(vec![Box::new(Knock { name: "knock", roles: vec![Role::Worker] })]);
    tokio::spawn(hub.run(std::future::pending()));
    let client = computer.client().await;
    let mut runner = computer.command(&["--log", "trace", "runner"]);
    let log = fs::File::create(home.join("runner.log")).unwrap();
    let _runner = runner.stdout(Stdio::null()).stderr(log).spawn().unwrap();

    let agent = agent(&client, &machine(&client).await).await;
    let kept = tempfile::NamedTempFile::new().unwrap();
    let knock = r#"tool knock {"at":"the door"}"#;
    let script = format!("tools\nkeep-token {}\n{knock}\nwait\n{knock}\nwait", kept.path().display());
    say(&client, &agent, &script).await;
    until_said(
        &client,
        &agent,
        "knock,list_tasks,publish_artifact,react,read_artifact,save_task,start_projectNot done yet",
    )
    .await;
    let token = fs::read_to_string(kept.path()).unwrap();
    assert!(token.starts_with("huxflux_agent_"));

    // The agent's token opens nothing else, and no other token opens its tools.
    let (_, approvals) = client.get("/v1/approvals").await;
    assert_eq!(
        (&approvals[0]["agent"], &approvals[0]["summary"]),
        (&json!(agent), &json!("Knock at the door."))
    );
    let answer = format!("/v1/approvals/{}/answer", approvals[0]["id"].as_str().unwrap());
    let approve = json!({ "answer": "approve" });
    let url = format!("http://{}", computer.address);
    let as_agent = Client::new(&url, Some(token.clone()));
    let policy = json!({ "scope": "default", "preset": "autonomous" });
    let settings = json!({ "settings": { "mode": "auto" } });
    let (_, state) = client.get(&format!("/v1/agents/{agent}")).await;
    let localhost = json!({ "workspace": state["workspace"] });
    for (path, content) in [
        ("/v1/localhost", &localhost),
        (answer.as_str(), &approve),
        ("/v1/policy/preset", &policy),
        (&format!("/v1/agents/{agent}/settings"), &settings),
    ] {
        assert_eq!(as_agent.refused(Method::POST, path, content).await, (401, "unknown_client".into()));
    }
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let (_, machine_token) = client.pair_machine("other").await;
    for other in [&client, &Client::new(&url, Some(machine_token))] {
        assert_eq!(other.refused(Method::POST, "/v1/mcp", &list).await, (401, "unknown_agent".into()));
    }

    client.post(&answer, &approve).await;
    until_said(&client, &agent, "heard The user approved this.").await;
    until_said(&client, &agent, &format!("{agent} knocked at the door")).await;

    assert_eq!(processes_with(&token), [""; 0]);
    let mut files = Vec::new();
    files_with(home, &token, &mut files);
    assert_eq!(files, [""; 0]);
    assert!(fs::metadata(home.join("runner.log")).unwrap().len() > 0, "there was a log to look in");
    assert!(fs::metadata(home.join("hub.log")).unwrap().len() > 0, "there was a log to look in");
    let mut hashes = Vec::new();
    files_with(home, &huxflux_kernel::hash_secret(&token), &mut hashes);
    assert!(!hashes.is_empty(), "the search finds what is there");

    client.post(&format!("/v1/agents/{agent}/stop"), &json!({})).await;
    let (_, state) = client.get(&format!("/v1/agents/{agent}")).await;
    let workspace = format!("/v1/workspaces/{}/remove", state["workspace"].as_str().unwrap());
    until(&client, &format!("/v1/agents/{agent}"), |agent| agent["activity"] == "idle").await;
    client.post(&workspace, &json!({ "discard_changes": true })).await;
    let ended = as_agent.refused(Method::POST, "/v1/mcp", &list).await;
    assert_eq!(ended, (401, "unknown_agent".into()), "the token ends with the agent");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_gets_the_tools_for_tasks() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let _runner = computer.start(&["runner"]).await;
    let agent = agent(&client, &machine(&client).await).await;
    say(&client, &agent, "tools").await;
    until_said(&client, &agent, "list_tasks,publish_artifact,react,read_artifact,save_task").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_without_mcp_uses_the_same_tools_as_commands() {
    let computer = Computer::with("no-mcp").await;
    let settings = Settings {
        home: computer.home.path().join("hub"),
        listen: computer.address,
        files: Limits::default(),
    };
    let hub = Hub::open(settings).await.unwrap();
    let hub = hub.with_tools(vec![Box::new(Knock { name: "knock", roles: vec![Role::Worker] })]);
    tokio::spawn(hub.run(std::future::pending()));
    let client = computer.client().await;
    let _runner = computer.start(&["runner"]).await;
    let agent = agent(&client, &machine(&client).await).await;

    let knock = "shell hux knock --at 'the door' && echo it is open";
    let script = format!("shell hux\nshell env\nshell command -v huxflux\n{knock}\nwait\n{knock}\nsay .");
    say(&client, &agent, &script).await;
    until_said(&client, &agent, "Not done yet").await;
    let (_, approvals) = client.get("/v1/approvals").await;
    assert_eq!(approvals[0]["summary"], "Knock at the door.");
    let answer = format!("/v1/approvals/{}/answer", approvals[0]["id"].as_str().unwrap());
    client.post(&answer, &json!({ "answer": "approve" })).await;
    until_said(&client, &agent, &format!("{agent} knocked at the door\nit is open\n[0].")).await;

    let said: String = transcript(&client, &agent).await.into_iter().map(|(_, text)| text).collect();
    assert!(said.contains("\n  knock  Knocks at a door.\n"), "{said}");
    assert!(said.contains("\nHUXFLUX_SOCKET="), "{said}");
    assert!(!said.contains("huxflux_agent_"), "the token stays with the runner: {said}");
    assert!(!said.contains("it is open\n[3]") && said.contains("end your turn.\n[3]"), "{said}");
    assert!(said.contains("\n[0][127]"), "only `hux` is added to the path: {said}");
}

//! The real programs with the limits that every agent has unless the user chooses others.
#![cfg(target_os = "linux")]

use crate::support::{Computer, machine, say, transcript, until};
use huxflux_hub::{Hub, Limits, Settings};
use huxflux_testkit::{Client, Knock, Service};
use huxflux_tools::Role;
use serde_json::{Value, json};
use tokio::process::Child;

struct Started {
    computer: Computer,
    client: Client,
    _runner: Child,
}

async fn limited(quirks: &str, script: &str) -> String {
    limited_with(quirks, script, None).await.0
}

/// Also returns the computer. With a service, the workers may use it.
async fn limited_with(quirks: &str, script: &str, service: Option<&Service>) -> (String, Started) {
    let computer = Computer::with(quirks).await;
    let home = computer.home.path();
    let settings = Settings { home: home.join("hub"), listen: computer.address, files: Limits::default() };
    let hub = Hub::open(settings).await.unwrap();
    let hub = hub.with_tools(vec![Box::new(Knock { name: "knock", roles: vec![Role::Worker] })]);
    tokio::spawn(hub.run(std::future::pending()));
    let client = computer.client().await;
    let mut runner = computer.command(&["runner"]);
    if let Some(service) = service {
        let trusted = home.join("trusted.pem");
        tokio::fs::write(&trusted, &service.certificate).await.unwrap();
        runner.env("SSL_CERT_FILE", trusted);
    }
    let runner = runner.env("SECRET_KEY", "s3cret").spawn().unwrap();
    let machine = machine(&client).await;

    let mut access = Value::Null;
    if let Some(service) = service {
        let hosts = [service.host()];
        let new = json!({ "name": "Service", "hosts": hosts, "sent_as": "bearer", "secret": service.token });
        let credential = client.post("/v1/credentials", &new).await["id"].clone();
        let new = json!({ "name": "With service", "credentials": [credential] });
        let profile = client.post("/v1/profiles", &new).await["id"].clone();
        access = json!({ "isolation": "restricted", "profile": profile });
    }
    client.post("/v1/access", &json!({ "scope": "default", "access": access })).await;
    let known = |machines: &Value| machines[0]["isolation"].as_array().is_some_and(|ways| !ways.is_empty());
    let machines = until(&client, "/v1/machines", known).await;
    let ways = machines[0]["isolation"].as_array().unwrap();
    let way = ways.iter().find(|way| way["isolation"] == "restricted").unwrap();
    assert_eq!(way["problem"], json!(null), "the limits can't be tested here, which is not a pass");

    let new = json!({ "name": "worker", "harness": "fake", "machine": machine });
    let agent = client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    let script = script.replace("HOME", home.to_str().unwrap()).replace("HUB", &computer.address.to_string());
    say(&client, &agent, &format!("{script}\nsay the end")).await;
    let path = format!("/v1/agents/{agent}");
    let done = |entries: &Value| {
        let last = &entries[0];
        last["kind"] == "text" && last["content"]["text"].as_str().unwrap().ends_with("the end")
    };
    until(&client, &format!("{path}/transcript"), done).await;
    let (_, about) = client.get(&format!("{path}/access")).await;
    assert_eq!(about["applies"]["isolation"], "restricted");
    let said = transcript(&client, &agent).await.into_iter().skip(1).map(|(_, text)| text + "\n").collect();
    (said, Started { computer, client, _runner: runner })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_can_not_become_the_user() {
    let script = "tools
shell cat HOME/hub/local-token
shell ls HOME/runner/runner.db
shell env | grep -c s3cret
shell curl --silent --max-time 5 --noproxy '*' http://HUB/v1/health && echo reachable
shell curl --silent --max-time 5 http://HUB/v1/health && echo reachable
shell echo kept > made.txt && cat made.txt";
    let said = limited("", script).await;
    let lines: Vec<_> = said.lines().collect();
    assert!(lines[0].contains("knock"), "tools work over MCP: {said}");
    assert_eq!(said.matches("No such file").count(), 2, "{said}");
    assert!(said.contains("0\n[1]"), "nothing of the runner's environment: {said}");
    assert!(!said.contains("reachable") && said.contains("[7]"), "the hub can't be reached: {said}");
    assert!(said.contains("kept\n[0]"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_reach_the_hub_from_inside() {
    let said = limited("no-mcp", "shell hux\nshell command -v huxflux").await;
    assert!(said.contains("\n  knock  Knocks at a door.\n"), "{said}");
    assert!(said.contains("[127]") || said.contains("[1]"), "only `hux` is added: {said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_uses_a_credential_that_is_nowhere_to_be_found() {
    let service = Service::start().await;
    let script = format!(
        "shell curl --silent --noproxy '' https://{}/work\nshell env; cat /proc/[0-9]*/environ | tr '\\0' ' '",
        service.host()
    );
    let (said, started) = limited_with("", &script, Some(&service)).await;
    assert!(said.starts_with("reached\n[0]"), "{said}");
    let (heard, token) = (service.heard(), service.token.as_str());
    assert!(heard.len() == 1 && heard[0].contains(token), "{heard:?}");

    let home = started.computer.home.path();
    let known = started.client.get("/v1/credentials").await.1;
    assert_eq!(known[0]["name"], "Service");
    let profiles = started.client.get("/v1/profiles").await.1;
    for text in [said, known.to_string(), profiles.to_string()] {
        assert!(!text.contains(token), "{text}");
    }
    let mut find = tokio::process::Command::new("grep");
    let found = find.args(["-rl", token]).arg(home).output().await.unwrap();
    let found = String::from_utf8(found.stdout).unwrap();
    assert!(!found.is_empty() && found.lines().all(|path| path.contains("/hub/hub.db")), "{found}");
    let mut find = tokio::process::Command::new("pgrep");
    assert_eq!(find.args(["-f", token]).output().await.unwrap().status.code(), Some(1));
}

//! Whole updates, with real processes and downloads. A version is a script that starts the program of this test and
//! says another number.
#![cfg(unix)]

use std::{
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_releases::{Channel, Key, Programs, Source};
use huxflux_testkit::{Client, Releases};
use serde_json::{Value, json};
use tokio::{
    process::{Child, Command},
    time::{sleep, timeout},
};

use crate::support::{Computer, SOON, agent, machine, say, signal, until, write_settings};

/// Ruins the database, as the worst version could.
const BROKEN: &str =
    "case \"$*\" in hub*) echo broken > \"$HUXFLUX_HOME/hub/hub.db\"; echo oh no >&2; exit 1;; esac";
/// Ruins it too, and never gets ready.
const STUCK: &str = "case \"$*\" in hub*) echo broken > \"$HUXFLUX_HOME/hub/hub.db\"; sleep 2; exit 1;; esac";

struct Installed {
    computer: Computer,
    releases: Arc<Releases>,
    programs: Programs,
}

pub(crate) fn script(version: &str, quirk: &str) -> Vec<u8> {
    let real = env!("CARGO_BIN_EXE_huxflux");
    format!(
        "#!/bin/sh\n{quirk}\nexport HUXFLUX_TEST_TRIAL=1 HUXFLUX_TEST_VERSION={version} HUXFLUX_TEST_PROGRAM=\"$0\"\nexec {real} \"$@\"\n"
    )
    .into_bytes()
}

/// Releases a version that is this program with another number.
pub(crate) fn publish(releases: &Releases, version: &str, quirk: &str) {
    let hux = PathBuf::from(env!("CARGO_BIN_EXE_huxflux")).with_file_name("hux");
    let hux = format!("#!/bin/sh\nexec {} \"$@\"\n", hux.display());
    let programs = [("huxflux", &*script(version, quirk)), ("hux", hux.as_bytes())];
    releases.publish("stable", version, &programs);
}

impl Installed {
    async fn new() -> Self {
        Self::on(Computer::new().await, Arc::new(Releases::start().await)).await
    }

    async fn on(computer: Computer, releases: Arc<Releases>) -> Self {
        let file = computer.home.path().join("settings.json");
        let mut settings: Value = serde_json::from_slice(&tokio::fs::read(file).await.unwrap()).unwrap();
        settings["updates"] = json!({ "from": releases.place, "key": releases.key() });
        write_settings(computer.home.path(), &settings).await;
        let programs = Programs::new(computer.home.path());
        let installed = Self { computer, releases, programs };
        installed.publish("1.0.0", "");
        let source =
            Source::new(installed.releases.place.clone(), vec![Key::new(&installed.releases.key()).unwrap()]);
        let (source, version) = (source.unwrap(), "1.0.0".parse().unwrap());
        let release = source.newest(Channel::Stable).await.unwrap().unwrap().0;
        installed.programs.add(&source, &release, |_| ()).await.unwrap();
        installed.programs.make_current(&version).await.unwrap();
        installed
    }

    fn publish(&self, version: &str, quirk: &str) {
        publish(&self.releases, version, quirk);
    }

    fn start(&self) -> Child {
        self.run(&["start"])
    }

    fn run(&self, arguments: &[&str]) -> Child {
        let mut command = Command::new(self.programs.link().join("huxflux"));
        command.args(arguments).env("HUXFLUX_HOME", self.computer.home.path());
        command.env("HUXFLUX_LISTEN", self.computer.address.to_string()).kill_on_drop(true);
        command.stdout(Stdio::null()).spawn().unwrap()
    }

    async fn update(&self, client: &Client, version: &str) {
        client.post("/v1/updates", &json!({ "automatic": "look" })).await;
        client.post("/v1/updates/look", &json!({})).await;
        client.post("/v1/updates/install", &json!({ "version": version, "when": "now" })).await;
    }

    /// Also while the hub starts again, when nobody answers.
    async fn until(&self, path: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let home = self.computer.home.path().join("hub/local-token");
        let (token, last) = (tokio::fs::read_to_string(home).await.unwrap(), Mutex::new(Value::Null));
        let http = reqwest::Client::new();
        let waiting = async {
            loop {
                let asked = http.get(format!("http://{}{path}", self.computer.address)).bearer_auth(&token);
                if let Ok(answer) = asked.send().await
                    && let Ok(answer) = answer.json::<Value>().await
                {
                    if wanted(&answer) {
                        return answer;
                    }
                    *last.lock().unwrap() = answer;
                }
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(SOON, waiting).await.unwrap_or_else(|_| panic!("{path} is {}", last.lock().unwrap()))
    }

    async fn until_version(&self, version: &str) {
        self.until("/v1/health", |health| health["version"] == version).await;
    }

    async fn until_said(&self, agent: &str, text: &str) {
        let is_there = |answer: &Value| answer["data"].to_string().contains(&format!("\"text\":\"{text}\""));
        self.until(&format!("/v1/agents/{agent}/transcript?limit=200"), is_there).await;
    }

    async fn until_ended(&self) -> Value {
        let waiting = async {
            loop {
                if let Some(outcome) = self.programs.outcome().await {
                    return json!({ "to": outcome.attempt.to.to_string(), "problem": outcome.problem });
                }
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(SOON, waiting).await.unwrap()
    }
}

#[tokio::test]
async fn the_hub_changes_while_an_agent_works_and_the_machine_follows_later() {
    let installed = Installed::new().await;
    let process = installed.start();
    let client = installed.computer.client().await;
    let machine = machine(&client).await;
    let agent = agent(&client, &machine).await;
    say(&client, &agent, "say one\nwait").await;
    installed.until_said(&agent, "one").await;
    installed.publish("1.1.0", "");
    installed.update(&client, "1.1.0").await;
    installed.until_version("1.1.0").await;
    let waits = |state: &Value| state["machines"][0]["step"]["kind"] == "waiting";
    let state = until(&client, "/v1/updates", waits).await;
    assert_eq!(state["machines"][0]["version"], "1.0.0");
    assert_eq!(state["machines"][0]["step"]["agents"], 1);
    client.post(&format!("/v1/agents/{agent}/stop"), &json!({})).await;
    let follows = |state: &Value| state["data"]["machines"][0]["version"] == "1.1.0";
    let state = &installed.until("/v1/updates", follows).await["data"];
    assert_eq!((&state["last"]["to"], &state["last"]["problem"]), (&json!("1.1.0"), &json!(null)));
    assert_eq!(installed.programs.current().await.unwrap().to_string(), "1.1.0");
    assert!(process.id().is_some(), "what watches it saw no end");
}

#[tokio::test]
async fn a_version_that_does_not_start_changes_nothing() {
    let installed = Installed::new().await;
    let _process = installed.start();
    let client = installed.computer.client().await;
    let machine = machine(&client).await;
    let agent = agent(&client, &machine).await;
    installed.publish("1.1.0", BROKEN);
    installed.update(&client, "1.1.0").await;
    let outcome = installed.until_ended().await;
    assert!(outcome["problem"].as_str().unwrap().contains("oh no"), "{outcome}");
    installed.until_version("1.0.0").await;
    assert_eq!(client.get(&format!("/v1/agents/{agent}")).await.1["id"], json!(agent));
    let state = until(&client, "/v1/updates", |state| state["wanted"].is_null()).await;
    assert_eq!((&state["version"], &state["last"]["to"]), (&json!("1.0.0"), &json!("1.1.0")));
    let reports = until(&client, "/v1/crashes", |all| !all.as_array().unwrap().is_empty()).await;
    assert_eq!(reports[0]["part"], "hub");
}

#[tokio::test]
async fn a_computer_that_is_turned_off_in_between_starts_as_it_was() {
    let installed = Installed::new().await;
    let mut process = installed.start();
    let client = installed.computer.client().await;
    let machine = machine(&client).await;
    let agent = agent(&client, &machine).await;
    installed.publish("1.1.0", STUCK);
    installed.update(&client, "1.1.0").await;
    let database = installed.computer.home.path().join("hub/hub.db");
    while !tokio::fs::read(&database).await.unwrap().starts_with(b"broken") {
        sleep(Duration::from_millis(5)).await;
    }
    signal(process.id().unwrap(), "KILL").await;
    process.wait().await.unwrap();
    let _again = installed.start();
    installed.until_version("1.0.0").await;
    let client = installed.computer.client().await;
    assert_eq!(client.get(&format!("/v1/agents/{agent}")).await.1["id"], json!(agent));
    assert!(installed.until_ended().await["problem"].as_str().unwrap().contains("was stopped"));
}

#[tokio::test]
async fn a_machine_elsewhere_downloads_and_checks_the_version_of_its_hub() {
    let hub = Installed::new().await;
    let machine = Installed::on(Computer::new().await, Arc::clone(&hub.releases)).await;
    hub.publish("1.1.0", "");
    let mut newer = hub.computer.command(&["hub"]);
    let _hub = newer.env("HUXFLUX_TEST_VERSION", "1.1.0").stdout(Stdio::null()).spawn().unwrap();
    let client = hub.computer.client().await;
    until(&client, "/v1/updates", |state| state["checked_at_ms"].is_i64()).await;
    let code = hub.computer.command(&["pair", "machine"]).output().await.unwrap().stdout;
    let (code, url) = (String::from_utf8(code).unwrap(), format!("http://{}", hub.computer.address));
    let runner = machine.run(&["runner", "--hub", &url, "--code", code.trim()]);
    let follows = |state: &Value| state["machines"][0]["version"] == "1.1.0";
    until(&client, "/v1/updates", follows).await;
    assert_eq!(machine.until_ended().await, json!({ "to": "1.1.0", "problem": null }));
    assert_eq!(machine.programs.current().await.unwrap().to_string(), "1.1.0");
    assert!(runner.id().is_some());
}

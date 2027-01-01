//! Runs the commands of the guide for app builders, and follows its rules with a small client.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    time::Duration,
};

use huxflux_testkit::{Client, Frame};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::transcript::{entries, follow};

const GUIDE: &str = include_str!("../../hub/GUIDE.md");

struct Example {
    hub: Child,
    /// The `export` lines that it printed.
    exports: Vec<(String, String)>,
}

impl Example {
    fn start() -> Self {
        let mut hub = Command::new(env!("CARGO_BIN_EXE_huxflux-example"))
            .args(["--away", "--listen", "127.0.0.1:0"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(hub.stdout.take().unwrap()).lines().map(Result::unwrap);
        let exports = lines
            .take_while(|line| !line.starts_with("End it"))
            .filter_map(|line| {
                let (name, value) = line.strip_prefix("export ")?.split_once('=')?;
                Some((name.to_owned(), value.to_owned()))
            })
            .collect();
        Self { hub, exports }
    }

    fn client(&self) -> Client {
        let value = |name| self.exports.iter().find(|(known, _)| known == name).unwrap().1.clone();
        Client::new(&value("HUB"), Some(value("LOCAL_TOKEN")))
    }
}

/// As with Ctrl+C, so that it deletes its folder.
impl Drop for Example {
    fn drop(&mut self) {
        Command::new("kill").args(["-INT", &self.hub.id().to_string()]).status().ok();
        self.hub.wait().ok();
    }
}

/// One hub for everything, because its day takes a few seconds.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_follows_the_guide_gets_a_client_that_works() {
    let example = tokio::task::spawn_blocking(Example::start).await.unwrap();
    run_commands(&example).await;
    let client = example.client();
    chat_over_bad_connections(&client).await;
    answer_everything(&client).await;
    tokio::task::spawn_blocking(move || drop(example)).await.unwrap();
}

async fn run_commands(example: &Example) {
    let mut commands = GUIDE.split("```sh\n").skip(1).map(|rest| rest.split("```").next().unwrap());
    assert_eq!(
        commands.next(),
        Some("cargo run -p huxflux-example -- --away\n"),
        "what this test does itself"
    );
    let commands: String = commands.collect();
    let folder = tempfile::tempdir().unwrap();
    let mut shell = tokio::process::Command::new("bash");
    shell.args(["-euxo", "pipefail", "-c", &commands]).current_dir(folder.path());
    shell.envs(example.exports.iter().cloned()).env("NO_PROXY", "127.0.0.1").kill_on_drop(true);
    let done =
        timeout(Duration::from_secs(20), shell.output()).await.expect("the commands should end").unwrap();
    let (said, steps) = (String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
    assert!(done.status.success(), "{said}\n{steps}");
}

/// Keeps a chat up to date with nothing but the events, over a connection that breaks after each of them.
async fn chat_over_bad_connections(client: &Client) {
    let machine = client.get("/v1/machines").await.1[0]["id"].take();
    let new = json!({ "harness": "scripted", "machine": machine, "message": { "text": "tools" } });
    let agent = client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    let transcript = format!("/v1/agents/{agent}/transcript");
    let (mut seq, all) = client.get(&transcript).await;
    let mut chat = entries(&all);
    loop {
        let mut events = client.follow(&format!("?after={seq}&topics=agent:{agent}")).await;
        let Frame { kind, data, .. } = events.next().await.unwrap();
        assert!(data["seq"].as_u64().unwrap() > seq, "nothing comes twice");
        seq = data["seq"].as_u64().unwrap();
        follow(&mut chat, &data);
        if kind == "turn.changed" && data["data"]["state"] == "finished" {
            break;
        }
    }
    assert!(chat.len() > 4, "{chat:?}");
    assert_eq!(chat, entries(&client.get(&transcript).await.1));
}

/// Sends what the table of the guide says to everything that waits.
async fn answer_everything(client: &Client) {
    let rows = GUIDE.lines().filter_map(|line| {
        let (pattern, rest) = line.strip_prefix("| `/v1/")?.split_once('`')?;
        let (kind, answer) = rest.split_once(" | ")?;
        Some((pattern, kind.trim_matches([' ', '(', ')', '`']), answer))
    });
    let rows: Vec<_> = rows.collect();
    let (_, needs) = client.get("/v1/needs-you").await;
    let repository = client.get("/v1/repositories").await.1[0]["id"].as_str().unwrap().to_owned();
    let mut answered = 0;
    for need in needs.as_array().unwrap() {
        let Some(address) = need["answer_at"].as_str() else { continue };
        let row = rows
            .iter()
            .find(|(pattern, kind, _)| fits(pattern, address) && (kind.is_empty() || need["kind"] == *kind));
        let (_, _, answer) = row.unwrap_or_else(|| panic!("the guide doesn't say how to answer {need}"));
        if address.starts_with("/v1/questions/") {
            continue;
        }
        let example = answer.split('`').nth(1).unwrap_or_default().replace("<repository>", &repository);
        let (method, address, content) = match example.strip_prefix("DELETE …") {
            Some(query) => (Method::DELETE, format!("{address}{query}"), Value::Null),
            None => (Method::POST, address.to_owned(), serde_json::from_str(&example).unwrap()),
        };
        let (status, reply) = client.send(method, &address, &content).await;
        assert!(status.is_success(), "{need}: {content}: {status} {reply}");
        answered += 1;
    }
    assert!(answered > 8, "only {answered}");
}

/// `…` is any one part.
fn fits(pattern: &str, address: &str) -> bool {
    let address: Vec<_> = address.trim_start_matches("/v1/").split('/').collect();
    let pattern: Vec<_> = pattern.split('/').collect();
    address.len() == pattern.len()
        && pattern.iter().zip(address).all(|(known, part)| *known == "…" || *known == part)
}

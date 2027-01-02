//! Real processes that are killed and stopped at bad moments.
#![cfg(unix)]

use std::{fmt::Write, time::Duration};

use crate::support::{Computer, agent, child_of, ended, machine, say, signal, transcript, until};
use huxflux_testkit::{Client, Frame};
use serde_json::Value;

/// What the agent says, piece by piece, and the script that makes it do so.
fn long_story() -> (String, String) {
    let (mut story, mut script) = (String::new(), String::new());
    for number in 0..20_000 {
        write!(story, "{number},").unwrap();
        writeln!(script, "say {number},").unwrap();
    }
    (story, script)
}

/// Follows the agent through every restart, and keeps what it saw.
struct Follower<'a> {
    client: &'a Client,
    topic: String,
    seen: u64,
    text: String,
    states: Vec<String>,
}

impl Follower<'_> {
    fn note(&mut self, frame: &Frame) {
        let id = frame.id.expect("no reset is expected");
        assert!(id > self.seen, "event {id} came after {}", self.seen);
        self.seen = id;
        let data = &frame.data["data"];
        match frame.kind.as_str() {
            "entry.added" if data["kind"] != "message" => {
                self.text += data["content"]["text"].as_str().unwrap_or_default();
            }
            "entry.text" => self.text += data["text"].as_str().unwrap(),
            "turn.changed" => self.states.push(data["state"].as_str().unwrap().to_owned()),
            _ => {}
        }
    }

    /// Until `enough`, or until the hub is gone.
    async fn follow(&mut self, enough: impl Fn(&Self) -> bool) {
        let mut events =
            self.client.follow(&format!("?after={}&topics=agent:{}", self.seen, self.topic)).await;
        while !enough(self) {
            let Some(frame) = events.next().await else { return };
            self.note(&frame);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn killing_the_hub_in_the_middle_of_a_turn_loses_and_repeats_nothing() {
    let computer = Computer::new().await;
    let mut hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let mut runner = computer.start(&["runner"]).await;
    let agent = agent(&client, &machine(&client).await).await;
    let (story, script) = long_story();
    say(&client, &agent, &script).await;
    say(&client, &agent, "say the end").await;

    let mut follower =
        Follower { client: &client, topic: agent.clone(), seen: 0, text: String::new(), states: vec![] };
    for _ in 0..3 {
        let before = follower.text.len();
        follower.follow(|follower| follower.text.len() > before + 1000).await;
        assert!(follower.text.len() < story.len(), "the turn ended before the hub was killed");
        hub.start_kill().unwrap();
        hub.wait().await.unwrap();
        hub = computer.start(&["hub"]).await;
        computer.client().await;
    }
    follower.follow(|follower| follower.text.ends_with("the end")).await;
    until(&client, &format!("/v1/agents/{agent}"), |agent| agent["activity"] == "idle").await;

    let expected =
        [("message", script.as_str()), ("text", &story), ("message", "say the end"), ("text", "the end")];
    let transcript = transcript(&client, &agent).await;
    let same = transcript.iter().map(|(kind, text)| (kind.as_str(), text.as_str())).eq(expected);
    let sizes: Vec<_> = transcript.iter().map(|(kind, text)| (kind, text.len())).collect();
    assert!(same, "{sizes:?}, expected {:?}", expected.map(|(kind, text)| (kind, text.len())));
    assert!(follower.text == story + "the end", "the events must say the same as the transcript");
    let ends = follower.states.iter().filter(|state| *state == "finished").count();
    assert!(ends <= 2 && !follower.states.contains(&"failed".into()), "{:?}", follower.states);

    // Until it is gone, it still holds its folder.
    hub.kill().await.unwrap();
    runner.kill().await.unwrap();
    let _hub = computer.start(&["hub"]).await;
    computer.client().await;
    assert_eq!(client.get("/v1/machines").await.1[0]["connected"], false, "nothing is connected yet");
}

/// Where the runner found the hub.
async fn paired_address(computer: &Computer) -> std::net::SocketAddr {
    let file = computer.home.path().join("runner/pairing.json");
    let find = async {
        loop {
            if let Ok(text) = tokio::fs::read(&file).await {
                let url: reqwest::Url =
                    serde_json::from_slice::<Value>(&text).unwrap()["hub"].as_str().unwrap().parse().unwrap();
                return url.socket_addrs(|| None).unwrap()[0];
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(crate::support::SOON, find).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_command_keeps_everything_running() {
    let mut computer = Computer::untouched("").await;
    // The hub chooses a port, and must keep it when it is started again.
    let parent = computer.command(&["--listen", "127.0.0.1:0"]).spawn().unwrap();
    computer.address = paired_address(&computer).await;
    let client = computer.client().await;
    let first_machine = machine(&client).await;
    let worker = agent(&client, &first_machine).await;
    say(&client, &worker, "say before\nwait\nsay after").await;
    let path = format!("/v1/agents/{worker}");
    until(&client, &format!("{path}/transcript"), |entries| entries[0]["content"]["text"] == "before").await;

    for private in ["hub", "runner"] {
        let folder = tokio::fs::metadata(computer.home.path().join(private)).await.unwrap();
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&folder.permissions()) & 0o777, 0o700);
    }

    let hub = child_of(&parent, "hub").await;
    signal(hub, "KILL").await;
    while child_of(&parent, "hub").await == hub {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let client = computer.client().await;
    assert_eq!(machine(&client).await, first_machine);
    until(&client, &path, |agent| agent["activity"] == "working").await;
    let content = serde_json::json!({ "text": "hello", "delivery": "this_turn" });
    client.post(&format!("{path}/messages"), &content).await;
    until(&client, &path, |agent| agent["activity"] == "idle").await;
    let mut said = transcript(&client, &worker).await;
    said.retain(|(kind, _)| kind == "text");
    let said: Vec<_> = said.into_iter().map(|(_, text)| text).collect();
    assert_eq!(said, ["before", "heard helloafter"]);

    let children = [child_of(&parent, "hub").await, child_of(&parent, "runner").await];
    signal(parent.id().unwrap(), "TERM").await;
    assert!(ended(parent).await.success());
    for child in children {
        assert!(!std::path::Path::new(&format!("/proc/{child}")).exists(), "{child} is still there");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_stays_behind_when_the_main_process_is_killed() {
    let computer = Computer::new().await;
    let mut parent = computer.command(&[]).spawn().unwrap();
    machine(&computer.client().await).await;
    parent.start_kill().unwrap();
    parent.wait().await.unwrap();
    // It works only once the others are gone, because they hold the folder and the port.
    let again = async {
        loop {
            let mut parent = computer.command(&[]).spawn().unwrap();
            tokio::select! {
                _ = parent.wait() => {}
                _ = machine_of(&computer) => return,
            }
        }
    };
    tokio::time::timeout(crate::support::SOON, again).await.unwrap();
}

async fn machine_of(computer: &Computer) -> String {
    tokio::time::sleep(Duration::from_secs(1)).await;
    machine(&computer.client().await).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_was_removed_must_be_paired_again() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;

    let other = Computer { address: computer.address, ..Computer::new().await };
    let refused = other.command(&["runner"]).output().await.unwrap();
    assert!(!refused.status.success());
    let code = computer.command(&["pair", "machine"]).output().await.unwrap().stdout;
    let code = String::from_utf8(code).unwrap();
    let runner = other.start(&["runner", "--code", code.trim(), "--name", "server"]).await;
    let first = machine(&client).await;
    assert_eq!(client.get("/v1/machines").await.1[0]["name"], "server");
    drop(runner);

    let mut runner = other.start(&["runner"]).await;
    assert_eq!(machine(&client).await, first, "the token is kept");
    client.send(reqwest::Method::DELETE, &format!("/v1/machines/{first}"), &Value::Null).await;
    // The hub on that computer isn't this one, so it can't pair by itself. Its agents go on.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(client.get("/v1/machines").await.1, serde_json::json!([]));
    assert!(runner.try_wait().unwrap().is_none());

    let _runner = computer.start(&["runner"]).await;
    let local = machine(&client).await;
    client.send(reqwest::Method::DELETE, &format!("/v1/machines/{local}"), &Value::Null).await;
    let is_new = |machines: &Value| machines[0]["connected"] == true && machines[0]["id"] != local.as_str();
    until(&client, "/v1/machines", is_new).await;
}

#[tokio::test]
async fn secrets_can_be_forgotten_when_their_key_is_lost() {
    let computer = Computer::new().await;
    let parent = computer.start(&["hub"]).await;
    computer.client().await;
    signal(parent.id().unwrap(), "TERM").await;
    assert!(ended(parent).await.success());
    tokio::fs::remove_file(computer.home.path().join("hub/hub.key")).await.unwrap();
    let output = computer.command(&["forget-secrets"]).output().await.unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let hub = computer.start(&["hub"]).await;
    signal(hub.id().unwrap(), "TERM").await;
    assert!(ended(hub).await.success());
}

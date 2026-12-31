//! Artifacts from an agent's folder to a browser, through real processes and only HTTP.
#![cfg(unix)]

use std::time::{Duration, Instant};

use huxflux_kernel::FileHash;
use huxflux_testkit::Client;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::support::{Computer, agent, machine, say, transcript, until};

/// Everything that the agent says until it has nothing more to do.
async fn said(client: &Client, agent: &str) -> String {
    until(client, &format!("/v1/agents/{agent}"), |agent| agent["activity"] == "idle").await;
    transcript(client, agent)
        .await
        .into_iter()
        .filter(|(kind, _)| kind == "text")
        .map(|(_, text)| text)
        .collect()
}

async fn view(client: &Client, artifact: &Value) -> String {
    let path = format!("/v1/artifacts/{}/view", artifact["id"].as_str().unwrap());
    client.post(&path, &json!({})).await["path"].as_str().unwrap().to_owned()
}

/// As a browser gets it, without a token.
async fn load(client: &Client, path: &str) -> String {
    let got = Client::new(client.url(), None).request(Method::GET, path).send().await.unwrap();
    assert_eq!(got.status(), StatusCode::OK, "{path}");
    got.text().await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_goes_from_the_agent_to_a_browser_and_comments_come_back() {
    let computer = Computer::new().await;
    let _all = computer.command(&["start"]).spawn().unwrap();
    let client = computer.client().await;
    let agent = agent(&client, &machine(&client).await).await;
    let make = "shell mkdir -p out && printf '<script src=\"a.js\"></script>' > out/index.html && printf 1 > out/a.js";
    let publish = r#"tool publish_artifact {"files":["out"],"title":"Sales","text":"Sales per region"}"#;
    let outside = r#"tool publish_artifact {"files":["../../../../etc/passwd"],"title":"a","text":"a"}"#;
    say(&client, &agent, &format!("{make}\n{publish}\n{outside}")).await;
    let text = said(&client, &agent).await;
    assert!(text.contains("Published as artifact 1, version 1."), "{text}");
    let artifacts = client.get("/v1/artifacts").await.1;
    assert_eq!(artifacts.as_array().unwrap().len(), 1, "{text}");
    let artifact = &artifacts[0];
    assert_eq!((&artifact["agent"], &artifact["kind"]), (&json!(agent), &json!("html")));

    let address = view(&client, artifact).await;
    assert!(load(&client, &address).await.contains("c/index.html"));
    assert_eq!(load(&client, &format!("{address}c/a.js")).await, "1");

    let path = format!("/v1/artifacts/{}", artifact["id"].as_str().unwrap());
    client.post(&format!("{path}/comments"), &json!({ "version": 1, "text": "say Bigger" })).await;
    client.post(&format!("{path}/comments/send"), &Value::Null).await;
    let messages = format!("/v1/agents/{agent}/transcript");
    let told = |entries: &Value| entries.to_string().contains("say Bigger");
    until(&client, &messages, told).await;
}

const FILES: usize = 20;

/// Every file of every version, as a client reads them.
async fn check_everything(client: &Client) -> usize {
    let artifacts = client.get("/v1/artifacts").await.1;
    for artifact in artifacts.as_array().unwrap() {
        let path = format!("/v1/artifacts/{}/versions/1", artifact["id"].as_str().unwrap());
        let manifest: Value = client.request(Method::GET, &path).send().await.unwrap().json().await.unwrap();
        let files = manifest["files"].as_array().unwrap();
        assert_eq!(files.len(), if artifact["title"] == "Many" { FILES } else { 1 });
        for file in files {
            let hash = file["sha256"].as_str().unwrap();
            let got = client.request(Method::GET, &format!("/v1/files/{hash}")).send().await.unwrap();
            assert_eq!(got.status(), StatusCode::OK, "{file}");
            assert_eq!(FileHash::of(&got.bytes().await.unwrap()).to_string(), hash);
        }
    }
    artifacts.as_array().unwrap().len()
}

#[derive(Clone, Copy)]
enum Moment {
    /// After the agent was told to publish something, in milliseconds.
    After(u64),
    /// Hits the save on a computer of any speed.
    AsSoonAsItCanBeSeen,
}

/// Kills the hub while an agent publishes something, next to what is there already.
async fn kill_during_a_save(moment: Moment) {
    let computer = Computer::new().await;
    let mut hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let _runner = computer.start(&["runner"]).await;
    let agent = agent(&client, &machine(&client).await).await;
    let publish = r#"tool publish_artifact {"files":["out"],"title":"Many","text":"Many files"}"#;
    let make =
        format!("shell mkdir -p out; head -c {} /dev/urandom | split -b 50000 - out/x", FILES * 50_000);
    let old = r#"tool publish_artifact {"files":["old.txt"],"title":"Old","text":"One file"}"#;
    say(&client, &agent, &format!("{make}; echo old > old.txt\n{old}")).await;
    let text = said(&client, &agent).await;
    assert!(text.contains("Published as artifact 1, version 1."), "{text}");

    say(&client, &agent, publish).await;
    match moment {
        Moment::After(wait) => sleep(Duration::from_millis(wait)).await,
        Moment::AsSoonAsItCanBeSeen => {
            while client.get("/v1/artifacts").await.1.as_array().unwrap().len() < 2 {}
        }
    }
    hub.start_kill().unwrap();
    hub.wait().await.unwrap();
    let _hub = computer.start(&["hub"]).await;
    computer.client().await;
    machine(&client).await;
    until(&client, &format!("/v1/agents/{agent}"), |agent| agent["activity"] == "idle").await;
    let whole = check_everything(&client).await;
    assert!((1..=2).contains(&whole), "{whole}");

    say(&client, &agent, &format!("shell echo new > out/xaa\n{publish}")).await;
    let text = said(&client, &agent).await;
    assert!(text.contains(&format!("Published as artifact {}, version 1.", whole + 1)), "{text}");
    assert_eq!(check_everything(&client).await, whole + 1);
}

/// One test for each moment, so that they run at the same time.
macro_rules! killing_the_hub_during_a_save_leaves_a_whole_artifact_or_none {
    ($($name:ident: $moment:expr,)*) => {
        mod killing_the_hub_during_a_save_leaves_a_whole_artifact_or_none {
            use super::{Moment, kill_during_a_save};

            $(
                #[tokio::test(flavor = "multi_thread")]
                async fn $name() {
                    kill_during_a_save($moment).await;
                }
            )*
        }
    };
}

killing_the_hub_during_a_save_leaves_a_whole_artifact_or_none! {
    at_once: Moment::After(0),
    after_40_ms: Moment::After(40),
    after_80_ms: Moment::After(80),
    after_160_ms: Moment::After(160),
    as_soon_as_it_can_be_seen: Moment::AsSoonAsItCanBeSeen,
}

/// The budget is in `plans/005-artifacts.md`. Run it like the others in `budgets.rs`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a quiet computer and a release build"]
#[expect(clippy::print_stdout, reason = "its numbers are for people")]
async fn opening_an_artifact_stays_within_its_budget() {
    let computer = Computer::new().await;
    let _all = computer.command(&["--log", "warn", "start"]).spawn().unwrap();
    let client = computer.client().await;
    let agent = agent(&client, &machine(&client).await).await;
    let make = "shell mkdir -p out; echo '<b>1</b>' > out/index.html; \
                for n in $(seq 499); do head -c 100000 /dev/urandom | base64 | head -c 100000 > out/$n.js; done";
    let publish = r#"tool publish_artifact {"files":["out"],"title":"Large","text":"As large as can be"}"#;
    say(&client, &agent, &format!("{make}\n{publish}")).await;
    let text = said(&client, &agent).await;
    let artifact = client.get("/v1/artifacts").await.1[0].take();
    assert_eq!(artifact["version"], 1, "{text}");
    let mut times = Vec::new();
    for _ in 0..200 {
        let started = Instant::now();
        let address = view(&client, &artifact).await;
        load(&client, &address).await;
        load(&client, &format!("{address}c/index.html")).await;
        times.push(started.elapsed());
    }
    times.sort_unstable();
    println!(
        "open 500 files of 50 MB: median {:?}, 99% {:?}, slowest {:?}",
        times[100], times[198], times[199]
    );
    assert!(times[198] < Duration::from_millis(100));
}

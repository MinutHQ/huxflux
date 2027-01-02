//! What somebody who builds an app sees of an update.

use std::time::Duration;

use huxflux_testkit::Client;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::program::Program;

const SOON: Duration = Duration::from_secs(15);

/// Also while the hub is away.
async fn until(program: &Program, wanted: impl Fn(&Value) -> bool) -> Value {
    let (http, url) = (reqwest::Client::new(), format!("{}/v1/updates", program.value("HUB")));
    let waiting = async {
        loop {
            let asked = http.get(&url).bearer_auth(program.value("LOCAL_TOKEN")).send().await;
            if let Ok(answer) = asked
                && let Ok(answer) = answer.json::<Value>().await
                && wanted(&answer["data"])
            {
                return answer["data"].clone();
            }
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

async fn install(client: &Client, version: &str) {
    client.post("/v1/updates/install", &json!({ "version": version, "when": "now" })).await;
}

#[tokio::test]
async fn one_update_works_and_the_next_goes_back() {
    let program = Program::start(&["--empty", "--updates=1"]);
    let client = program.client();
    let state = until(&program, |state| state["available"]["version"] == "1.1.0").await;
    assert_eq!((&state["version"], &state["cannot"]), (&json!("1.0.0"), &json!(null)));
    assert_eq!(state["step"], json!(null), "nothing starts before somebody asks");
    install(&client, "1.1.0").await;
    until(&program, |state| state["step"]["kind"] == "downloading" && state["step"]["done"] != 0).await;
    until(&program, |state| state["version"] == "1.1.0").await;
    until(&program, |state| state["last"]["to"] == "1.1.0").await;
    until(&program, |state| state["machines"][0]["step"]["kind"] == "downloading").await;
    let state = until(&program, |state| state["machines"][0]["version"] == "1.1.0").await;
    assert_eq!(state["last"]["problem"], json!(null));

    client.post("/v1/updates/look", &json!({})).await;
    install(&client, "1.2.0").await;
    let state = until(&program, |state| state["last"]["to"] == "1.2.0").await;
    assert_eq!(state["version"], "1.1.0");
    assert!(state["last"]["problem"].as_str().unwrap().contains("always fails"), "{state}");
}

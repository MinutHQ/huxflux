//! A task from the board to done: a real hub, runner and agent program, and only HTTP in between.
#![cfg(target_os = "linux")]

use crate::support::{Computer, machine, transcript, until};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_tries_until_the_gates_of_its_task_pass() {
    let computer = Computer::with("reads-prose").await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;

    // The fake agent does what the lines of a message say. The gate fails once, and its output reaches the agent.
    let finished = r#"tool save_task {"state":"finished"}"#;
    let gate = format!("test -e tried || {{ touch tried; echo '{finished}'; exit 1; }}");
    let gates = json!([{ "kind": "command", "name": "tests", "command": gate }]);
    let new = json!({ "title": "Do it", "text": finished, "gates": gates });
    let task = client.post("/v1/tasks", &new).await["id"].as_str().unwrap().to_owned();
    let to = json!({ "to": "new", "harness": "fake", "machine": machine });
    let agent = client.post(&format!("/v1/tasks/{task}/assign"), &to).await["id"].clone();

    let done = until(&client, &format!("/v1/tasks/{task}"), |task| task["state"] == "done").await;
    assert_eq!((&done["check"]["round"], &done["worker"]["agent"]), (&json!(2), &agent));
    let said = transcript(&client, agent.as_str().unwrap()).await;
    let failure = said.iter().filter(|(kind, text)| kind == "message" && text.contains("ended with 1"));
    assert_eq!(failure.count(), 1, "{said:?}");
}

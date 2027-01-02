//! A project from the user's message to its result: a real hub, runner, agent program and repository.
#![cfg(target_os = "linux")]

use crate::support::{Computer, git, machine, repository, say, transcript, until};
use serde_json::{Value, json};

const FINISHED: &str = r#"tool save_task {"state":"finished"}"#;

/// What the leader does to plan a task that adds a file, and to start its worker.
fn planned(number: u32, file: &str) -> String {
    let save = "git -c user.name=Test -c user.email=test@example.com commit --quiet --message";
    let work = format!("shell echo {file} > {file}.txt && git add . && {save} {file}\n{FINISHED}");
    let task = json!({ "title": format!("Add {file}"), "text": work });
    format!("tool save_task {task}\ntool start_worker {}", json!({ "task": number }))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_goes_from_a_message_to_merged_work() {
    let computer = Computer::with("reads-prose").await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    let repository = repository(&computer, &client, &machine).await;
    let new = json!({ "name": "helper", "harness": "fake", "machine": machine, "repository": repository });
    let leader = client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned();

    // An ordinary agent finds that this is more work, and the user approves its plan with changes.
    let wanted = json!({ "name": "Two files", "goal": "Add them", "workers": 5 });
    say(&client, &leader, &format!("tool start_project {wanted}")).await;
    let projects = until(&client, "/v1/projects", |all| all[0]["needs_attention"] == "proposal").await;
    assert_eq!((&projects[0]["state"], &projects[0]["leader"]), (&json!("draft"), &json!(leader)));
    let path = format!("/v1/projects/{}", projects[0]["id"].as_str().unwrap());

    // The first check of the two fails, whichever it is. What it prints makes that worker try again.
    let tried = computer.home.path().join("tried");
    let gate = format!("if mkdir {} 2>/dev/null; then echo '{FINISHED}'; exit 1; fi", tried.display());
    let approved = json!({
        "answer": "approve", "workers": 2, "preset": "collaborative",
        "goal": format!("Add both\n{}\n{}", planned(1, "one"), planned(2, "two")),
        "gates": [{ "kind": "command", "name": "tests", "command": gate }],
    });
    client.post(&format!("{path}/proposal"), &approved).await;

    let heard = format!("/v1/agents/{leader}/transcript?limit=200");
    let is_last = |entry: &Value| {
        let text = entry.to_string();
        text.contains("is merged into") && text.contains("Nothing else is planned")
    };
    until(&client, &heard, |said| said.as_array().unwrap().iter().any(is_last)).await;
    let project = client.get(&path).await.1;
    assert_eq!((&project["state"], &project["merges"]), (&json!("active"), &json!([])), "{project}");
    assert_eq!(project["agents"].as_array().unwrap().len(), 3);
    let line = project["lines"][0]["line"].as_str().unwrap();
    let folder = computer.home.path().join("repository");
    assert_eq!(git(&folder, &["ls-tree", "--name-only", line]).await, "a.txt\none.txt\ntwo.txt\n");
    assert_eq!(git(&folder, &["ls-tree", "--name-only", "main"]).await, "a.txt\n");

    let tasks = client.get("/v1/tasks/finished").await.1;
    let rounds = |task: &Value| task["check"]["round"].as_u64().unwrap();
    let mut rounds: Vec<_> = tasks.as_array().unwrap().iter().map(rounds).collect();
    rounds.sort_unstable();
    assert_eq!(rounds, [1, 2], "one of them failed once");
    let said = transcript(&client, &leader).await;
    let told = said.iter().filter(|(_, text)| text.contains("is done and its work is merged into"));
    assert!((1..=2).contains(&told.count()), "each is told once, or both together: {said:?}");
}

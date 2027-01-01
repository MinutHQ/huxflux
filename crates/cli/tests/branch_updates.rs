//! An app brings the newest work of the main line into a workspace.
#![cfg(target_os = "linux")]

use crate::support::{Computer, git, machine, repository, say, until};
use reqwest::Method;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_gets_the_newest_work_as_the_user_prefers() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    let repository = repository(&computer, &client, &machine).await;
    let own = computer.home.path().join("repository");
    for (name, value) in [("user.name", "Me"), ("user.email", "me@example.com"), ("commit.gpgsign", "false")]
    {
        git(&own, &["config", name, value]).await;
    }
    let new = json!({ "name": "worker", "harness": "fake", "machine": machine, "repository": repository });
    let agent = client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    let all = until(&client, "/v1/workspaces", |all| all[0]["state"] == "ready").await;
    let path = format!("/v1/workspaces/{}", all[0]["id"].as_str().unwrap());
    let folder: std::path::PathBuf = all[0]["folder"].as_str().unwrap().into();
    let update = format!("{path}/update");

    let ours = async |name: &str| {
        tokio::fs::write(folder.join(name), "ours\n").await.unwrap();
        client.post(&format!("{path}/commit"), &json!({ "message": name })).await
    };
    let theirs = async |name: &str| {
        tokio::fs::write(own.join(name), "theirs\n").await.unwrap();
        git(&own, &["add", "."]).await;
        git(&own, &["commit", "--quiet", "--message", name]).await;
    };
    ours("mine.txt").await;
    theirs("one.txt").await;

    say(&client, &agent, "wait").await;
    let chat = format!("/v1/agents/{agent}");
    until(&client, &chat, |agent| agent["activity"] == "working").await;
    assert_eq!(client.refused(Method::POST, &update, &json!({})).await, (409, "agent_working".into()));
    client.post(&format!("{chat}/stop"), &json!({})).await;
    until(&client, &chat, |agent| agent["activity"] == "idle").await;

    let parents = async || git(&folder, &["log", "-1", "--format=%P"]).await.split_whitespace().count();
    assert_eq!(client.post(&update, &json!({})).await["result"], "updated");
    assert_eq!(parents().await, 2, "a merge, without a choice");
    assert_eq!(client.post(&update, &json!({})).await["result"], "up_to_date");

    theirs("two.txt").await;
    client.post("/v1/source-control", &json!({ "update_with": "rebase" })).await;
    assert_eq!(client.post(&update, &json!({})).await["result"], "updated");
    assert_eq!(parents().await, 1);
    let changed = format!("{path}/changes");
    let only_mine = |list: &serde_json::Value| {
        let files = list["files"].as_array().unwrap();
        files.len() == 1 && files[0]["path"] == "mine.txt"
    };
    client.post(&format!("{changed}/read"), &json!({})).await;
    until(&client, &changed, only_mine).await;

    theirs("same.txt").await;
    ours("same.txt").await;
    let conflicts = client.post(&update, &json!({ "with": "merge" })).await;
    assert_eq!(conflicts, json!({ "result": "conflicts", "paths": ["same.txt"] }));
}

//! What an app shows of a workspace: a real hub and runner, real files and only HTTP in between.
#![cfg(target_os = "linux")]

use crate::support::{Computer, machine, repository, until};
use serde_json::json;
use tokio::{fs, time::timeout};

#[tokio::test(flavor = "multi_thread")]
async fn an_app_sees_changed_files_as_they_change() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    let added = repository(&computer, &client, &machine).await;
    let new = json!({ "name": "worker", "harness": "fake", "machine": machine, "repository": added });
    client.post("/v1/agents", &new).await;
    let workspaces = until(&client, "/v1/workspaces", |all| all[0]["state"] == "ready").await[0].clone();
    let id = workspaces["id"].as_str().unwrap();
    let list = format!("/v1/workspaces/{id}/changes");
    let (seq, nothing) = client.get(&list).await;
    assert!(nothing["read_at_ms"].is_null() && nothing["files"] == json!([]), "{nothing}");

    let mut events = client.follow(&format!("?after={seq}&topics=workspace:{id}&show={id}")).await;
    let file = std::path::Path::new(workspaces["folder"].as_str().unwrap()).join("a.txt");
    fs::write(file, "one\ntwo\n").await.unwrap();
    let changed = async {
        loop {
            let frame = events.next().await.unwrap();
            if frame.kind == "workspace.changes" && frame.data["data"]["files"] != json!([]) {
                return frame.data["data"]["files"].clone();
            }
        }
    };
    let expected = json!([{ "path": "a.txt", "kind": "edited", "lines": { "added": 1, "removed": 0 } }]);
    assert_eq!(timeout(crate::support::SOON, changed).await.unwrap(), expected);
    assert_eq!(client.get(&list).await.1["files"], expected);
    client.post(&format!("{list}/read"), &json!(null)).await;
}

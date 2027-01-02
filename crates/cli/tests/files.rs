//! A file on its way from the user to an agent and back, through real processes and only HTTP.
#![cfg(unix)]

use huxflux_kernel::FileHash;
use reqwest::{Method, StatusCode, header::RANGE};
use serde_json::json;

use crate::support::{Computer, agent, machine, until};

#[tokio::test(flavor = "multi_thread")]
async fn a_file_goes_to_an_agent_and_another_one_comes_back() {
    let computer = Computer::new().await;
    let _all = computer.command(&["start"]).spawn().unwrap();
    let client = computer.client().await;
    let agent = agent(&client, &machine(&client).await).await;

    let (hash, size) = (FileHash::of(b"one"), 3);
    let start = json!({ "files": [{ "hash": hash, "size": size }] });
    assert_eq!(client.post("/v1/uploads", &start).await["files"][0]["present"], false);
    let sent = client.request(Method::PUT, &format!("/v1/uploads/{hash}")).body("one").send().await.unwrap();
    assert_eq!(sent.status(), StatusCode::OK);
    let script = "shell printf two > report.txt\nfiles";
    let message = json!({ "text": script, "files": [{ "hash": hash, "name": "a.txt" }] });
    client.post(&format!("/v1/agents/{agent}/messages"), &message).await;
    let transcript = format!("/v1/agents/{agent}/transcript");
    until(&client, &transcript, |entries| entries[0]["kind"] == "text").await;
    // The text arrives in pieces, and is complete once the turn has ended.
    until(&client, &format!("/v1/agents/{agent}"), |agent| agent["activity"] == "idle").await;
    let entries = until(&client, &transcript, |_| true).await;
    assert_eq!(entries[0]["content"]["text"], "[0]a.txt=one");

    let files = format!("/v1/agents/{agent}/files");
    client.post(&files, &json!({ "path": "report.txt" })).await;
    let file = until(&client, &files, |files| files[0]["file"].is_object()).await[0]["file"].clone();
    assert_eq!((&file["name"], &file["size"]), (&json!("report.txt"), &json!(3)));
    let path = format!("/v1/files/{}?name=report.txt", file["hash"].as_str().unwrap());
    let part = client.request(Method::GET, &path).header(RANGE, "bytes=1-").send().await.unwrap();
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.text().await.unwrap(), "wo");
}

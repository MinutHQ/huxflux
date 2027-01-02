use std::collections::BTreeMap;

use huxflux_kernel::FileHash;
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};

use crate::support::{Home, home};

/// The status of each success, by the request and when it is so.
async fn statuses(home: &Home) -> BTreeMap<(String, String), u16> {
    let mut seen = BTreeMap::new();
    let mut note = async |request: &str, when: &str, ask: RequestBuilder| {
        let answer = ask.send().await.unwrap();
        seen.insert((request.to_owned(), when.to_owned()), answer.status().as_u16());
        answer.bytes().await.ok().and_then(|body| serde_json::from_slice::<Value>(&body).ok())
    };
    let hash = FileHash::of(b"file");
    let missing = json!({ "sha256": [hash.to_string()] });
    let post =
        |path: &str, body: &Value| home.ask(Method::POST, path).header("idempotency-key", "a").json(body);
    let put = |path: &str| home.ask(Method::PUT, &format!("{path}/files/{hash}")).body("file");
    let first = home.package("1", Value::Null).await;
    let new = json!({ "space": "general", "manifest": first });
    let made = note("POST /artifacts", "it was created", post("/artifacts", &new)).await.unwrap();
    note("POST /artifacts", "the key was used before", post("/artifacts", &new)).await;
    note("POST /spaces/{space}/missing", "", post("/spaces/general/missing", &missing)).await;
    note("PUT /spaces/{space}/files/{sha256}", "", put("/spaces/general")).await;

    let path = format!("/artifacts/{}", made["id"].as_str().unwrap());
    note("POST /artifacts/{id}/missing", "", post(&format!("{path}/missing"), &missing)).await;
    note("PUT /artifacts/{id}/files/{sha256}", "", put(&path)).await;
    let versions = format!("{path}/versions");
    let next = json!({ "basedOn": made["current"], "manifest": home.package("2", Value::Null).await });
    let request = "POST /artifacts/{id}/versions";
    note(request, "it was added", post(&versions, &next)).await;
    note(request, "it is the current version already", post(&versions, &next)).await;

    let comments = format!("{path}/comments");
    let text = json!({ "version": made["current"], "text": "Hi" });
    let request = "POST /artifacts/{id}/comments";
    let comment = note(request, "it was added", post(&comments, &text)).await.unwrap();
    note(request, "the key was used before", post(&comments, &text)).await;
    let comment = format!("{comments}/{}", comment["id"].as_str().unwrap());
    let change = home.ask(Method::PATCH, &comment).json(&json!({ "resolved": true }));
    note("PATCH /artifacts/{id}/comments/{comment}", "", change).await;
    note("DELETE /artifacts/{id}/comments/{comment}", "", home.ask(Method::DELETE, &comment)).await;

    let old = format!("{versions}/{}", made["current"].as_str().unwrap());
    note("DELETE /artifacts/{id}/versions/{version}", "", home.ask(Method::DELETE, &old)).await;
    note("DELETE /artifacts/{id}", "", home.ask(Method::DELETE, &path)).await;
    seen
}

#[tokio::test]
async fn it_answers_with_the_status_that_the_protocol_says() {
    let examples: Value =
        serde_json::from_str(include_str!("../../commonartifacts/examples/answers.json")).unwrap();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let expected = examples["answers"].as_array().unwrap().iter().map(|answer| {
        let status = u16::try_from(answer["status"].as_u64().unwrap()).unwrap();
        ((text(&answer["request"]), text(&answer["if"])), status)
    });
    let expected =
        expected.filter(|((request, _), _)| !request.contains("/data/")).collect::<BTreeMap<_, _>>();
    assert_eq!(statuses(&home().await).await, expected);
}

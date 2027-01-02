use std::time::{Duration, Instant};

use crate::support::{hub, local_client, start};
use huxflux_kernel::FileHash;
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test]
async fn everything_can_be_done_over_http() {
    let home = hub().await;
    let client = &home.client;
    let description: Value = serde_json::from_str(&huxflux_hub::openapi().unwrap()).unwrap();
    assert_eq!(client.send(Method::GET, "/v1/openapi.json", &Value::Null).await.1, description);
    let (machine, _) = client.pair_machine("laptop").await;
    let (_, machines) = client.get("/v1/machines").await;
    assert_eq!((&machines[0]["name"], &machines[0]["connected"]), (&json!("laptop"), &json!(false)));
    assert_eq!(machines[0]["harnesses"], json!([]));

    let new = json!({ "name": "app", "url": "https://example.com/app.git" });
    let repository = client.post("/v1/repositories", &new).await["id"].take();
    let path = format!("/v1/repositories/{}/folder", repository.as_str().unwrap());
    client.post(&path, &json!({ "machine": machine, "folder": "/home/me/app" })).await;
    assert_eq!(client.get("/v1/repositories").await.1[0]["id"], repository);

    let new = json!({ "name": "worker", "harness": "claude", "machine": machine, "repository": repository });
    let agent = client.post("/v1/agents", &new).await["id"].take();
    let path = |rest: &str| format!("/v1/agents/{}{rest}", agent.as_str().unwrap());
    let (_, details) = client.get(&path("")).await;
    assert_eq!((&details["activity"], &details["machine"]), (&json!("idle"), &json!(machine)));
    assert_eq!(client.get("/v1/agents").await.1, json!([details]));

    let first = client.post(&path("/messages"), &json!({ "text": "one" })).await["id"].take();
    let second = client.post(&path("/messages"), &json!({ "text": "two" })).await["id"].take();
    let (_, queue) = client.get(&path("/queue")).await;
    assert_eq!((&queue[0]["id"], &queue[1]["id"]), (&first, &second));
    client.post(&format!("/v1/messages/{}/cancel", second.as_str().unwrap()), &Value::Null).await;
    assert_eq!(client.get(&path("/queue")).await.1.as_array().unwrap().len(), 1);
    client.post(&path("/stop"), &Value::Null).await;
    assert_eq!(client.get(&path("")).await.1["activity"], "idle");
    assert_eq!(client.get(&path("/transcript?limit=5")).await.1, json!([]));
    assert_eq!(client.get(&path("/questions")).await.1, json!([]));

    client.post(&path("/settings"), &json!({ "settings": { "mode": "plan", "model": "large" } })).await;
    client.post(&path("/settings"), &json!({ "settings": { "model": null } })).await;
    let settings = json!({ "harness": "claude", "chosen": { "mode": "plan" }, "offered": null, "offered_to_another": false, "known": { "plan": null, "fast": null } });
    assert_eq!(client.get(&path("/settings")).await.1, settings);

    client.post(&path("/name"), &json!({ "name": "Mine" })).await;
    let (_, named) = client.get(&path("")).await;
    assert_eq!((&named["name"], &named["name_source"]), (&json!("Mine"), &json!("user")));
    client.post("/v1/naming", &json!({ "by": "off" })).await;
    let naming = client.get("/v1/naming").await.1;
    assert_eq!((&naming["by"], &naming["line_prefix"]), (&json!("off"), &json!("huxflux/")));

    let (_, workspaces) = client.get("/v1/workspaces").await;
    let workspace = format!("/v1/workspaces/{}", workspaces[0]["id"].as_str().unwrap());
    let work = client.get(&format!("{workspace}/work")).await.1;
    assert_eq!(work, json!({ "lines": [], "published": [], "saved": [] }));
    client.post(&format!("{workspace}/remove"), &json!({})).await;
    assert_eq!(client.get(&workspace).await.1["state"], "removing");

    assert_eq!(
        client.get(&format!("/v1/pulls?state=open&agent={}", agent.as_str().unwrap())).await.1,
        json!([])
    );
    assert_eq!(client.send(Method::GET, "/v1/pulls?state=great", &Value::Null).await.0.as_u16(), 400);
    let unknown = json!({ "agent": agent, "url": "https://elsewhere.example/a/b/1" });
    let (status, problem) = client.send(Method::POST, "/v1/pulls/link", &unknown).await;
    assert_eq!((status.as_u16(), &problem["error"]["code"]), (400, &json!("unknown_address")));

    let path = format!("/v1/machines/{machine}");
    assert_eq!(client.send(Method::DELETE, &path, &Value::Null).await.0.as_u16(), 204);
    assert_eq!(client.get("/v1/machines").await.1, json!([]));
}

#[tokio::test]
async fn mistakes_get_an_error_with_a_stable_code() {
    let home = hub().await;
    let gone = "agt_00000000000000000000000000000000";
    let gone_workspace = "wsp_00000000000000000000000000000000";
    let gone_pull = "/v1/pulls/pul_00000000000000000000000000000000";
    let cases = [
        (Method::GET, format!("{gone_pull}/merge"), Value::Null, 404, "pull_not_found"),
        (Method::POST, format!("{gone_pull}/merge"), json!({ "commit": "c" }), 404, "pull_not_found"),
        (Method::POST, format!("{gone_pull}/merge"), json!({}), 400, "invalid_body"),
        (Method::POST, format!("{gone_pull}/draft"), json!({ "draft": true }), 404, "pull_not_found"),
        (Method::POST, format!("{gone_pull}/reviewers"), json!({}), 404, "pull_not_found"),
        (Method::GET, "/v1/nothing".to_owned(), Value::Null, 404, "no_such_endpoint"),
        (Method::DELETE, "/v1/agents".into(), Value::Null, 400, "wrong_method"),
        (Method::GET, "/v1/agents/7".into(), Value::Null, 400, "invalid_id"),
        (Method::GET, format!("/v1/agents/{gone}"), Value::Null, 404, "agent_not_found"),
        (Method::GET, format!("/v1/agents/{gone}/transcript"), Value::Null, 404, "agent_not_found"),
        (Method::GET, format!("/v1/agents/{gone}/queue"), Value::Null, 404, "agent_not_found"),
        (Method::GET, format!("/v1/agents/{gone}/questions"), Value::Null, 404, "agent_not_found"),
        (Method::GET, format!("/v1/agents/{gone}/settings"), Value::Null, 404, "agent_not_found"),
        (Method::GET, format!("/v1/agents/{gone}/transcript?limit=x"), Value::Null, 400, "invalid_query"),
        (Method::POST, "/v1/repositories".into(), json!({}), 400, "invalid_body"),
        (Method::POST, "/v1/repositories".into(), json!({ "name": "" }), 400, "invalid_name"),
        (Method::GET, "/v1/events?topics=".into(), Value::Null, 400, "invalid_topics"),
        (Method::GET, "/v1/events?show=x".into(), Value::Null, 400, "invalid_id"),
        (Method::GET, "/v1/events?looking_at=x".into(), Value::Null, 400, "invalid_id"),
        (Method::GET, format!("/v1/events?show={gone_workspace}"), Value::Null, 404, "workspace_not_found"),
        (
            Method::GET,
            format!("/v1/workspaces/{gone_workspace}/changes"),
            Value::Null,
            404,
            "workspace_not_found",
        ),
    ];
    for (method, path, content, status, code) in cases {
        let refused = home.client.refused(method.clone(), &path, &content).await;
        assert_eq!(refused, (status, code.into()), "{method} {path}");
    }
}

#[tokio::test]
async fn a_repeated_request_makes_one_agent_also_across_a_restart() {
    let home = hub().await;
    let (machine, _) = home.client.pair_machine("laptop").await;
    let new = json!({ "name": "worker", "harness": "claude", "machine": machine });
    let create = async |client: &Client| {
        let request = client.request(Method::POST, "/v1/agents").header("Idempotency-Key", "k");
        request.json(&new).send().await.unwrap().json::<Value>().await.unwrap()
    };
    let first = create(&home.client).await;
    assert_eq!(create(&home.client).await, first);
    home.hub.end().await;

    let hub = start(home.folder.path().into()).await;
    let client = local_client(&hub, &home.folder).await;
    assert_eq!(create(&client).await, first);
    assert_eq!(client.get("/v1/agents").await.1.as_array().unwrap().len(), 1);
}

#[test]
fn the_saved_description_of_the_api_is_up_to_date() {
    let saved = include_str!("../openapi.json").trim_end();
    let how = "If the change is intended, run `cargo run -p huxflux-cli --bin huxflux -- openapi > crates/hub/openapi.json`.";
    assert!(huxflux_hub::openapi().unwrap() == saved, "The API has changed. {how}");
}

/// Finds names from the code that were described instead of the words that requests and answers use.
#[test]
fn every_described_word_is_one_that_the_api_uses() {
    fn words(value: &Value, found: &mut Vec<String>) {
        if let Some(words) = value["enum"].as_array() {
            found.extend(words.iter().filter_map(Value::as_str).map(Into::into));
        }
        let inner: Vec<_> = match value {
            Value::Object(fields) => fields.values().collect(),
            Value::Array(items) => items.iter().collect(),
            _ => return,
        };
        for value in inner {
            words(value, found);
        }
    }
    let api: Value = serde_json::from_str(&huxflux_hub::openapi().unwrap()).unwrap();
    let mut found = Vec::new();
    words(&api, &mut found);
    assert!(found.len() > 50);
    // HTTP writes its methods like this.
    found.retain(|word| !["POST", "PUT", "DELETE"].contains(&word.as_str()));
    found.retain(|word| word.chars().any(char::is_uppercase));
    assert_eq!(found, [""; 0]);
}

/// The system otherwise keeps the end of an answer back for 40 ms, for every file of an artifact.
#[tokio::test]
async fn the_end_of_an_answer_is_sent_at_once() {
    let home = hub().await;
    let content = vec![b'a'; 50_000];
    let hash = FileHash::of(&content);
    let new = json!({ "files": [{ "hash": hash, "size": content.len() }] });
    home.client.post("/v1/uploads", &new).await;
    let put = home.client.request(Method::PUT, &format!("/v1/uploads/{hash}?from=0")).body(content.clone());
    assert!(put.send().await.unwrap().status().is_success());
    let mut late = 0;
    for _ in 0..100 {
        let started = Instant::now();
        let got = home.client.request(Method::GET, &format!("/v1/files/{hash}")).send().await.unwrap();
        assert_eq!(got.bytes().await.unwrap(), content);
        late += u32::from(started.elapsed() >= Duration::from_millis(40));
    }
    assert!(late <= 10, "{late} of 100");
    home.hub.end().await;
}

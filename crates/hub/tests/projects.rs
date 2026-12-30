use crate::support::hub;
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test]
async fn projects_work_over_http() {
    let home = hub().await;
    let client = &home.client;
    let (machine, _) = client.pair_machine("laptop").await;
    let leader = json!({ "is": "new", "harness": "claude", "machine": machine });
    let new = json!({ "name": "Dark mode", "goal": "Everywhere", "leader": leader });
    let id = client.post("/v1/projects", &new).await["id"].clone();
    let path = |rest: &str| format!("/v1/projects/{}{rest}", id.as_str().unwrap());
    let (_, all) = client.get("/v1/projects").await;
    assert_eq!((&all[0]["id"], &all[0]["state"], &all[0]["gates"]), (&id, &json!("draft"), &json!([])));

    let early = client.refused(Method::POST, &path("/state"), &json!({ "to": "active" })).await;
    assert_eq!(early, (409, "limits_missing".into()));
    let early = client.refused(Method::POST, &path("/proposal"), &json!({ "answer": "approve" })).await;
    assert_eq!(early, (409, "no_proposal".into()));
    client.post(&path(""), &json!({ "workers": 2, "tokens": 1000, "preset": "supervised" })).await;
    client.post(&path("/state"), &json!({ "to": "active" })).await;
    let (_, project) = client.get(&path("")).await;
    assert_eq!((&project["workers"], &project["preset"]), (&json!(2), &json!("supervised")));

    let other = json!({ "name": "helper", "harness": "claude", "machine": machine });
    let other = client.post("/v1/agents", &other).await["id"].clone();
    client.post(&path("/leader"), &json!({ "agent": other })).await;
    let (_, project) = client.get(&path("")).await;
    assert_eq!((&project["leader"], project["agents"].as_array().unwrap().len()), (&other, 2));
    let nothing = json!({});
    let unknown =
        client.refused(Method::POST, "/v1/projects/prj_00000000000000000000000000000001", &nothing).await;
    assert_eq!(unknown, (404, "project_not_found".into()));
    client.post(&path("/state"), &json!({ "to": "closed" })).await;
    assert_eq!(client.get(&path("")).await.1["needs_attention"], Value::Null);
}

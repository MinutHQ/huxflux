use crate::support::hub;
use serde_json::json;

#[tokio::test]
async fn everything_that_waits_is_listed_and_can_be_answered_at_its_address() {
    let home = hub().await;
    let client = &home.client;
    assert_eq!(client.get("/v1/needs-you").await.1, json!([]));
    let id = client.post("/v1/tasks", &json!({ "title": "Paint" })).await["id"].clone();
    let task = format!("/v1/tasks/{}", id.as_str().unwrap());
    let (machine, _) = client.pair_machine("laptop").await;
    let worker = json!({ "to": "new", "harness": "claude", "machine": machine });
    client.post(&format!("{task}/assign"), &worker).await;
    let mut events = client.follow("?topics=needs-you").await;
    client.post(&format!("{task}/state"), &json!({ "to": "blocked", "reason": "Which color?" })).await;
    let changed = events.next().await.unwrap();
    assert_eq!((changed.kind.as_str(), &changed.data["data"]["count"]), ("needs_you.changed", &json!(1)));

    let (_, needs) = client.get("/v1/needs-you").await;
    let need = &needs[0];
    assert_eq!((&need["kind"], &need["title"]), (&json!("blocked"), &json!("#1 Paint")));
    assert_eq!((&need["text"], &need["task"]), (&json!("Which color?"), &id));
    client.post(need["answer_at"].as_str().unwrap(), &json!({ "to": "working", "text": "Blue" })).await;
    assert_eq!(client.get("/v1/needs-you").await.1, json!([]));
    assert_eq!(events.next().await.unwrap().data["data"]["removed"], json!([need["key"]]));
}

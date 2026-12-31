use crate::support::{hub, local_client, start};
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test]
async fn how_far_a_chat_was_read_is_the_same_for_every_device_and_after_a_restart() {
    let home = hub().await;
    let client = &home.client;
    let (machine, _) = client.pair_machine("laptop").await;
    let new = json!({ "name": "worker", "harness": "claude", "machine": machine });
    let agent = client.post("/v1/agents", &new).await["id"].take();
    let path = |rest: &str| format!("/v1/agents/{}{rest}", agent.as_str().unwrap());
    assert_eq!(client.get(&path("")).await.1["reading"]["unread"], false);

    let mut other_device = client.follow(&format!("?topics=agent:{}", agent.as_str().unwrap())).await;
    client.post(&path("/unread"), &Value::Null).await;
    let heard = other_device.next().await.unwrap();
    assert_eq!((heard.kind.as_str(), &heard.data["data"]["unread"]), ("agent.reading_changed", &json!(true)));
    assert_eq!(client.get("/v1/agents").await.1[0]["reading"], heard.data["data"]);
    // That device opens the chat with what it has heard last.
    client.post(&path("/read"), &json!({ "to": heard.id })).await;
    assert_eq!(other_device.next().await.unwrap().data["data"]["unread"], false);
    client.post(&path("/unread"), &Value::Null).await;
    let (_, before) = client.get(&path("")).await;
    let refused =
        client.refused(Method::POST, "/v1/turns/trn_00000000000000000000000000000001/dismiss", &Value::Null);
    assert_eq!(refused.await, (404, "turn_not_found".into()));

    home.hub.end().await;
    let hub = start(home.folder.path().into()).await;
    let client = local_client(&hub, &home.folder).await;
    let (seq, after) = client.get(&path("")).await;
    assert_eq!((&after["reading"], &after["reading"]["marked_unread"]), (&before["reading"], &json!(true)));
    client.post(&path("/read"), &json!({ "to": seq })).await;
    assert_eq!(client.get(&path("")).await.1["reading"]["unread"], false);
}

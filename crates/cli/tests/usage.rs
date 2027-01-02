//! What an agent reports, from its program to the API.

use serde_json::{Value, json};

use crate::support::{Computer, agent, machine, say, until};

#[tokio::test]
async fn what_an_agent_uses_reaches_every_app() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let _runner = computer.start(&["runner"]).await;
    let machine = machine(&client).await;
    let agent = agent(&client, &machine).await;
    say(&client, &agent, "tokens 100\nused 500 1000 0.25\nquota 40").await;

    let path = format!("/v1/agents/{agent}/usage");
    let usage = until(&client, &path, |usage| usage["costs"][0].is_object()).await;
    let parts = json!({ "total": 100, "input": 0, "cache_read": 90, "cache_written": 0, "output": 10 });
    let costs = json!([{ "currency": "USD", "micros": 250_000 }]);
    let sum = json!({ "tokens": parts, "costs": costs, "turns": 1, "turns_unknown": 0 });
    let with = |sum: &Value, more: Value| {
        let mut all = sum.clone();
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        all
    };
    assert_eq!(usage, with(&sum, json!({ "context": { "tokens": 500, "size": 1000 } })));

    let (_, turns) = client.get(&format!("{path}/turns")).await;
    assert_eq!((turns.as_array().unwrap().len(), &turns[0]["tokens"]), (1, &parts));
    let next = format!("{path}/turns?before={}", turns[0]["turn"].as_str().unwrap());
    assert_eq!(client.get(&next).await.1, json!([]));

    let (_, period) = client.get("/v1/usage?days=2&time_zone=Europe/Stockholm").await;
    assert_eq!(period["all"], sum);
    assert_eq!(
        period["harnesses"],
        json!([with(&sum, json!({ "machine": machine, "harness": "fake", "account": "first" }))])
    );
    let limits = until(&client, "/v1/usage/limits", |limits| limits[0].is_object()).await;
    assert_eq!(limits[0]["pools"][0]["meters"][0]["used_percent"], 40.0);
}

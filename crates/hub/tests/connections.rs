use crate::support::hub;
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};

async fn mcp(client: &Client, method: &str, params: Value) -> (u16, Value) {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let (status, answer) = client.send(Method::POST, "/mcp", &message).await;
    (status.as_u16(), answer)
}

fn opened() -> Value {
    json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } })
}

#[tokio::test]
async fn a_key_opens_what_is_for_outside_agents_and_nothing_else() {
    let home = hub().await;
    let (machine, _) = home.client.pair_machine("laptop").await;
    let rights = json!({
        "repositories": [], "machines": [machine], "harnesses": ["claude"], "access": { "runs_in": "machine", "level": "full" }, "workers": 1, "tokens": 1000,
    });
    let new = json!({ "name": "planner", "rights": rights });
    let made = home.client.post("/v1/connections", &new).await;
    let outside = Client::new(&home.hub.url, Some(made["key"].as_str().unwrap().into()));
    let (status, answer) = mcp(&outside, "initialize", opened()).await;
    assert_eq!((status, &answer["result"]["protocolVersion"]), (200, &json!("2025-11-25")));

    let api: Value = serde_json::from_str(&huxflux_hub::openapi().unwrap()).unwrap();
    for (path, methods) in api["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            if operation["security"] == json!([{}]) {
                continue;
            }
            let method: Method = method.to_uppercase().parse().unwrap();
            let refusal = outside.refused(method.clone(), path, &json!({})).await;
            assert_eq!(refusal, (401, "unknown_client".into()), "{method} {path}");
        }
    }
    assert_eq!(mcp(&home.client, "initialize", opened()).await.0, 401, "nor does an app get in here");
    let agents = outside.send(Method::POST, "/v1/mcp", &json!({})).await;
    assert_eq!(agents.0, 401);

    let stranger = Client::new(&home.hub.url, None);
    let (_, card) = stranger.send(Method::GET, "/.well-known/agent-card.json", &Value::Null).await;
    assert_eq!(card["name"], json!("Huxflux"));
    let tasks =
        async |client: &Client| client.send(Method::GET, "/a2a/tasks?A2A-Version=1.0", &json!({})).await;
    assert_eq!(tasks(&outside).await.0, 200);
    assert_eq!(tasks(&home.client).await.0, 401);

    let path = format!("/v1/connections/{}", made["id"].as_str().unwrap());
    home.client.send(Method::DELETE, &path, &Value::Null).await;
    assert_eq!(mcp(&outside, "initialize", opened()).await.0, 401);
    assert_eq!(tasks(&outside).await.0, 401);
}

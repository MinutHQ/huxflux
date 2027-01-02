//! What agents outside reach at the hub's web address: their part of the API, and nothing of the rest.

use huxflux_testkit::WebAddresses;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::time::{Duration, sleep, timeout};

use crate::support::{Home, SOON, hub};

async fn until(home: &Home, state: &str) -> Value {
    let waiting = async {
        loop {
            let outside = home.client.get("/v1/remote").await.1["outside"].take();
            if outside["state"] == state {
                return outside;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

async fn send(home: &Home, path: &str, content: &Value) {
    let sent = home.client.request(Method::POST, path).json(content).send().await.unwrap();
    assert_eq!(sent.status(), 204);
}

#[tokio::test]
async fn agents_outside_reach_only_their_part_and_only_once_the_user_allowed_it() {
    let (home, places) = (hub().await, WebAddresses::start().await);
    let on = json!({ "on": true, "issuer": places.issuer.directory });
    let early = home.client.refused(Method::POST, "/v1/remote/outside", &on).await;
    assert_eq!(early, (409, "no_relay".into()));
    send(&home, "/v1/remote", &json!({ "relay": places.relay })).await;
    until(&home, "off").await;
    send(&home, "/v1/remote/outside", &on).await;
    let outside = until(&home, "open").await;
    assert_eq!(outside["certificates"].as_array().unwrap().len(), 1);
    let address = outside["address"].as_str().unwrap();

    let (machine, machine_key) = home.client.pair_machine("laptop").await;
    let rights = json!({
        "repositories": [], "machines": [machine], "harnesses": ["claude"],
        "access": { "runs_in": "machine", "level": "full" }, "workers": 1, "tokens": 1000,
    });
    let made = home.client.post("/v1/connections", &json!({ "name": "planner", "rights": rights })).await;
    let key = made["key"].as_str().unwrap();
    let (known, stranger) = (places.client(address, Some(key)), places.client(address, None));
    let (_, card) = stranger.send(Method::GET, "/.well-known/agent-card.json", &Value::Null).await;
    assert_eq!(card["supportedInterfaces"][0]["url"], format!("{address}/a2a"));
    let opened = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" },
    } });
    assert_eq!(known.send(Method::POST, "/mcp", &opened).await.0, 200);
    assert_eq!(known.send(Method::GET, "/a2a/tasks?A2A-Version=1.0", &Value::Null).await.0, 200);

    // Neither the user's app nor a machine gets in here, whatever it asks for.
    let app = home.client.token().unwrap();
    for (who, status) in [(key, 200), (app, 401), (&machine_key, 401)] {
        let client = places.client(address, Some(who));
        assert_eq!(client.send(Method::POST, "/mcp", &opened).await.0, status);
        let api: Value = serde_json::from_str(&huxflux_hub::openapi().unwrap()).unwrap();
        for (path, methods) in api["paths"].as_object().unwrap() {
            for method in methods.as_object().unwrap().keys() {
                let method: Method = method.to_uppercase().parse().unwrap();
                let refusal = client.refused(method.clone(), path, &json!({})).await;
                assert_eq!(refusal, (404, "no_such_endpoint".into()), "{method} {path}");
            }
        }
    }

    let path = format!("/v1/connections/{}", made["id"].as_str().unwrap());
    home.client.send(Method::DELETE, &path, &Value::Null).await;
    assert_eq!(known.send(Method::POST, "/mcp", &opened).await.0, 401);
    home.hub.end().await;
}

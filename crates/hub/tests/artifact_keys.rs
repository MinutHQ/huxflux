use crate::support::hub;
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test]
async fn the_key_of_another_system_opens_artifacts_and_nothing_else() {
    let home = hub().await;
    let new = json!({
        "name": "Planner", "reach": { "kind": "everything" }, "can": ["read", "use", "comment", "write"],
    });
    let made = home.client.post("/v1/artifact-keys", &new).await;
    let system = Client::new(&home.hub.url, Some(made["key"].as_str().unwrap().into()));
    let spaces = "/common-artifacts/v1/spaces";
    let status = async |path: &str| system.send(Method::GET, path, &Value::Null).await.0.as_u16();
    assert_eq!(status(spaces).await, 200);
    assert_eq!(status("/.well-known/common-artifacts").await, 200);

    let api: Value = serde_json::from_str(&huxflux_hub::openapi().unwrap()).unwrap();
    let described = api["paths"].as_object().unwrap().iter().flat_map(|(path, methods)| {
        let methods = methods.as_object().unwrap().keys();
        methods.map(move |method| (method.to_uppercase().parse::<Method>().unwrap(), path.as_str()))
    });
    // The rest isn't for apps, and the last one doesn't exist yet.
    let others = [
        (Method::GET, "/v1/openapi.json"),
        (Method::GET, "/v1/events"),
        (Method::GET, "/v1/runner"),
        (Method::POST, "/v1/mcp"),
        (Method::POST, "/v1/uploads"),
        (Method::POST, "/mcp"),
        (Method::GET, "/a2a/tasks"),
        (Method::GET, "/.well-known/agent-card.json"),
        (Method::GET, "/v1/added-later"),
    ];
    let mut asked = 0;
    for (method, path) in described.chain(others) {
        let refusal = system.refused(method.clone(), path, &json!({})).await;
        assert_eq!(refusal, (403, "only_artifacts".into()), "{method} {path}");
        asked += 1;
    }
    assert!(asked > 200, "{asked}");

    let listed = home.client.get("/v1/artifact-keys").await.1;
    assert!(listed[0]["last_used_at_ms"].is_i64(), "{listed}");
    assert!(!listed.to_string().contains(made["key"].as_str().unwrap()));
    let path = format!("/v1/artifact-keys/{}", made["id"].as_str().unwrap());
    home.client.send(Method::DELETE, &path, &Value::Null).await;
    assert_eq!(status(spaces).await, 401);
    let refusal = system.refused(Method::GET, "/v1/agents", &json!({})).await;
    assert_eq!(refusal, (403, "only_artifacts".into()));
}

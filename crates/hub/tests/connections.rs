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

/// Everything but the browser and the app, whose parts this plays.
#[tokio::test]
async fn a_system_connects_once_the_user_allows_it_in_their_app() {
    const BACK: &str = "https://agents.example/back";
    let home = hub().await;
    let (machine, _) = home.client.pair_machine("laptop").await;
    let hub = &home.hub.url;
    let stranger = Client::new(hub, None);
    let about = json!({ "client_name": "Helper", "redirect_uris": [BACK] });
    let client = stranger.send(Method::POST, "/oauth/register", &about).await.1["client_id"].clone();
    // The pair from RFC 7636.
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client.as_str().unwrap())
        .append_pair("redirect_uri", BACK)
        .append_pair("response_type", "code")
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
        .finish();
    let browser = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none());
    let browser = browser.build().unwrap();
    let started = browser.get(format!("{hub}/oauth/authorize?{query}")).send().await.unwrap();
    let page = format!("{hub}{}", started.headers()["location"].to_str().unwrap());
    let shown = browser.get(&page).send().await.unwrap().text().await.unwrap();
    let code = shown.split_once("<strong>").unwrap().1.get(..4).unwrap().to_owned();

    let needs = home.client.get("/v1/needs-you").await.1;
    let need = needs.as_array().unwrap().iter().find(|need| need["kind"] == json!("connect")).unwrap();
    assert!(!need.to_string().contains(&code), "only the page shows it: {need}");
    let rights = json!({
        "repositories": [], "machines": [machine], "harnesses": ["claude"], "access": { "runs_in": "machine", "level": "full" }, "workers": 1, "tokens": 1000,
    });
    let allow = json!({ "code": code, "name": "My helper", "picture": null, "rights": rights });
    home.client.post(need["answer_at"].as_str().unwrap(), &allow).await;
    let connections = home.client.get("/v1/connections").await.1;
    assert_eq!(connections[0]["name"], json!("My helper"));

    let back = browser.get(&page).send().await.unwrap();
    let back: url::Url = back.headers()["location"].to_str().unwrap().parse().unwrap();
    let grant = back.query_pairs().next().unwrap().1.into_owned();
    let trade = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", &grant)
        .append_pair("client_id", client.as_str().unwrap())
        .append_pair("redirect_uri", BACK)
        .append_pair("code_verifier", "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")
        .finish();
    let tokens = browser.post(format!("{hub}/oauth/token")).body(trade).send().await.unwrap();
    let tokens: Value = tokens.json().await.unwrap();
    let access = tokens["access_token"].as_str().unwrap();
    let outside = Client::new(hub, Some(access.into()));
    assert_eq!(mcp(&outside, "initialize", opened()).await.0, 200);
    for path in ["/v1/needs-you", "/v1/connect-requests", "/v1/connections"] {
        assert_eq!(outside.refused(Method::GET, path, &Value::Null).await.0, 401, "{path}");
    }
}

use std::sync::Arc;

use crate::support::{added, hub, knock, own, token_for};
use huxflux_kernel::{AgentId, Error, Result};
use huxflux_policy::{Answer, Caller, answer_request, waiting_requests};
use huxflux_testkit::{Client, Hub};
use huxflux_tools::{AddedCall, Audience, Outside, Role, Tools, add_tools, routes};
use huxflux_web::Web;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::net::TcpListener;

const PATH: &str = "/v1/mcp";

async fn serve(hub: &Hub, tools: Arc<Tools>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = routes(tools).with_state(Web::new(hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

async fn ask(client: &Client, method: &str, params: Value) -> (u16, Value) {
    let message = json!({ "jsonrpc": "2.0", "id": "x", "method": method, "params": params });
    let (status, mut answer) = client.send(Method::POST, PATH, &message).await;
    assert_eq!((&answer["jsonrpc"], &answer["id"]), (&json!("2.0"), &json!("x")));
    let part = if answer["result"].is_null() { "error" } else { "result" };
    (status.as_u16(), answer[part].take())
}

fn new(mut params: Value) -> Value {
    params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28" });
    params
}

#[tokio::test]
async fn old_and_new_clients_find_and_call_the_tools() {
    let hub = hub();
    let agent = AgentId::generate();
    let token = token_for(&hub, agent).await.reveal().to_owned();
    let client = Client::new(&serve(&hub, knock(&[Role::Worker])).await, Some(token));

    let (_, opened) = ask(&client, "initialize", json!({ "protocolVersion": "2025-06-18" })).await;
    assert_eq!((&opened["protocolVersion"], &opened["instructions"]), (&json!("2025-06-18"), &Value::Null));
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(client.send(Method::POST, PATH, &ready).await, (reqwest::StatusCode::ACCEPTED, Value::Null));
    let (_, found) = ask(&client, "server/discover", new(json!({}))).await;
    assert_eq!(
        (&found["supportedVersions"][0], &found["resultType"]),
        (&json!("2026-07-28"), &json!("complete"))
    );

    let (_, old) = ask(&client, "tools/list", json!({})).await;
    let (_, listed) = ask(&client, "tools/list", new(json!({}))).await;
    assert_eq!(old, listed);
    assert_eq!((&listed["tools"][0]["name"], &listed["cacheScope"]), (&json!("knock"), &json!("private")));

    let call = json!({ "name": "knock", "arguments": { "at": "a" } });
    let (status, waiting) = ask(&client, "tools/call", new(call.clone())).await;
    assert_eq!((status, &waiting["isError"]), (200, &json!(false)));
    let text = waiting["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("has been asked"), "{text}");
    let id = hub.read(waiting_requests).await[0].id;
    hub.write(move |tx| answer_request(tx, Caller::User, id, Answer::Approve)).await.unwrap();
    let (_, done) = ask(&client, "tools/call", call).await;
    assert_eq!(done["content"][0]["text"], format!("{agent} knocked at a"));

    let broken = json!({ "name": "knock", "arguments": { "at": "broken" } });
    ask(&client, "tools/call", new(broken.clone())).await;
    let id = hub.read(waiting_requests).await[0].id;
    hub.write(move |tx| answer_request(tx, Caller::User, id, Answer::Approve)).await.unwrap();
    let (status, failed) = ask(&client, "tools/call", new(broken)).await;
    assert_eq!((status, &failed["isError"]), (200, &json!(true)));
    assert_eq!(failed["content"][0]["text"], "The door is broken.");

    let (status, error) = ask(&client, "tools/call", new(json!({ "name": "fly" }))).await;
    assert_eq!((status, &error["code"]), (400, &json!(-32602)));
}

#[tokio::test]
async fn only_an_agents_own_token_opens_it() {
    let hub = hub();
    let url = serve(&hub, knock(&[Role::Worker])).await;
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let nobody = Client::new(&url, None).refused(Method::POST, PATH, &list).await;
    assert_eq!(nobody, (401, "token_missing".into()));
    let wrong = Client::new(&url, Some("huxflux_agent_00".into())).refused(Method::POST, PATH, &list).await;
    assert_eq!(wrong, (401, "unknown_agent".into()));
}

#[tokio::test]
async fn there_is_no_stream_and_no_session_to_end() {
    let client = Client::new(&serve(&hub(), knock(&[])).await, None);
    for method in [Method::GET, Method::DELETE] {
        assert_eq!(client.send(method, PATH, &Value::Null).await.0.as_u16(), 405);
    }
}

struct Echo;

#[async_trait::async_trait]
impl Outside for Echo {
    async fn answer(&self, call: AddedCall) -> Result<String> {
        let text = call.arguments["text"].as_str().map(|text| format!("{} says {text}", call.source));
        text.ok_or_else(|| Error::invalid("plugin_refused", "Say something."))
    }
}

#[tokio::test]
async fn added_tools_are_listed_last_and_answered_from_outside() {
    let hub = hub();
    let token = token_for(&hub, AgentId::generate()).await.reveal().to_owned();
    hub.write(|tx| add_tools(tx, "acme.a", &[added("a_echo")], Audience::default())).await.unwrap();
    let echo = Arc::new(own(&[Role::Worker]).with_outside(Arc::new(Echo)));
    let client = Client::new(&serve(&hub, echo).await, Some(token.clone()));
    let (_, listed) = ask(&client, "tools/list", json!({})).await;
    let names: Vec<_> = listed["tools"].as_array().unwrap().iter().map(|tool| &tool["name"]).collect();
    assert_eq!(names, ["knock", "a_echo"], "the start stays the same for a cache");

    let call = |arguments: Value| json!({ "name": "a_echo", "arguments": arguments });
    let (_, said) = ask(&client, "tools/call", call(json!({ "text": "hi" }))).await;
    assert_eq!((&said["content"][0]["text"], &said["isError"]), (&json!("acme.a says hi"), &json!(false)));
    let (_, refused) = ask(&client, "tools/call", call(json!({}))).await;
    assert_eq!(
        (&refused["content"][0]["text"], &refused["isError"]),
        (&json!("Say something."), &json!(true))
    );

    let alone = Client::new(&serve(&hub, knock(&[Role::Worker])).await, Some(token));
    let (_, nobody) = ask(&alone, "tools/call", call(json!({ "text": "hi" }))).await;
    assert_eq!(nobody["isError"], json!(true));
}

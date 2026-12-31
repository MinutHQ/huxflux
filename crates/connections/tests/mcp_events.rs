use std::time::Duration;

use crate::support::{VERSION, World, connect, form, mcp, rights};
use huxflux_kernel::OutsideRequestId;
use huxflux_testkit::Client;
use reqwest::{Method, Response};
use serde_json::{Value, json};
use tokio::time::timeout;

const POLL: &str = "events/poll";

struct Stream {
    response: Response,
    text: String,
}

impl Stream {
    async fn open(client: &Client, name: &str, cursor: Value) -> Self {
        let params = json!({
            "name": name, "cursor": cursor,
            "_meta": { "io.modelcontextprotocol/protocolVersion": VERSION },
        });
        let message = json!({ "jsonrpc": "2.0", "id": "s", "method": "events/stream", "params": params });
        let request = client.request(Method::POST, "/mcp").json(&message);
        let request = request.header("mcp-protocol-version", VERSION).header("mcp-method", "events/stream");
        let response = request.header("mcp-name", name).send().await.unwrap();
        assert_eq!(response.status(), 200);
        Self { response, text: String::new() }
    }

    /// `None` once the hub has closed it.
    async fn next(&mut self) -> Option<Value> {
        loop {
            if let Some((frame, rest)) = self.text.split_once("\n\n") {
                let message = serde_json::from_str(frame.strip_prefix("data: ").unwrap()).unwrap();
                self.text = rest.into();
                return Some(message);
            }
            let chunk = timeout(Duration::from_secs(10), self.response.chunk()).await.unwrap().ok()??;
            self.text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }

    async fn expect(&mut self, what: &str) -> Value {
        let message = self.next().await.unwrap();
        assert_eq!(message["method"], json!(format!("notifications/events/{what}")), "{message}");
        assert_eq!(message["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], json!("s"));
        message["params"].clone()
    }
}

#[tokio::test]
async fn a_client_polls_from_where_it_was() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (_, known) = mcp(&client, "events/list", json!({}), false).await;
    assert_eq!(known["events"].as_array().unwrap().len(), 5);
    let poll = async |name: &str, more: Value| {
        let mut params = more;
        params["name"] = json!(name);
        mcp(&client, POLL, params, false).await.1
    };
    let first = poll("request.finished", json!({})).await;
    assert_eq!((&first["events"], &first["truncated"]), (&json!([]), &json!(false)));
    let (id, turn) = world.working("Go").await;
    world.asks(turn, form("Which one?")).await;
    world.refresh().await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    let from = json!({ "cursor": first["cursor"] });
    let ended = poll("request.finished", from.clone()).await;
    assert_eq!(ended["events"].as_array().unwrap().len(), 1, "{ended}");
    assert_eq!((&ended["events"][0]["data"]["request"], &ended["hasMore"]), (&json!(id), &json!(false)));
    let asked = poll("request.needs_input", from.clone()).await;
    assert_eq!(asked["events"][0]["name"], json!("request.needs_input"));
    let after = poll("request.finished", json!({ "cursor": ended["cursor"] })).await;
    assert_eq!(after["events"], json!([]));
    let another =
        json!({ "cursor": first["cursor"], "arguments": { "request": OutsideRequestId::generate() } });
    assert_eq!(poll("request.finished", another).await["events"], json!([]));

    let wrong = poll("agent.changed", from).await;
    assert_eq!((&wrong["code"], &wrong["data"]["kind"]), (&json!(-32023), &json!("event")));
    assert_eq!(poll("request.finished", json!({ "cursor": "x" })).await["code"], json!(-32602));
    let (_, webhook) = mcp(&client, "events/subscribe", json!({ "name": "request.finished" }), false).await;
    assert_eq!(webhook["code"], json!(-32026));
}

#[tokio::test]
async fn others_hear_nothing() {
    let mut world = World::new().await;
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let other = world.client(&theirs).await;
    let (_, turn) = world.working("Go").await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    let params = json!({ "name": "request.finished", "cursor": "0" });
    assert_eq!(mcp(&other, POLL, params, false).await.1["events"], json!([]));
}

#[tokio::test]
async fn a_stream_catches_up_goes_on_and_ends_with_the_key() {
    let mut world = World::new().await;
    world.follow_along();
    let client = world.serve().await;
    let start = json!(world.last_events().await.to_string());
    let (first, turn) = world.working("Go").await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    let mut stream = Stream::open(&client, "request.finished", start.clone()).await;
    let active = stream.expect("active").await;
    assert_eq!((&active["cursor"], &active["truncated"]), (&start, &json!(false)));
    assert_eq!(stream.expect("event").await["data"]["request"], json!(first));
    let (second, turn) = world.working("Go on").await;
    world.finish(turn, "Done").await;
    let event = stream.expect("event").await;
    assert_eq!((&event["data"]["request"], &event["cursor"]), (&json!(second), &event["eventId"]));
    world.take_back().await;
    assert_eq!(stream.expect("terminated").await["error"]["code"], json!(-32024));
    assert_eq!(stream.next().await.unwrap()["result"]["resultType"], json!("complete"));
    assert_eq!(stream.next().await, None);
}

#[tokio::test]
async fn streams_that_nobody_reads_are_limited() {
    let world = World::new().await;
    let client = world.serve().await;
    let mut open = Vec::new();
    for _ in 0..16 {
        open.push(Stream::open(&client, "request.finished", Value::Null).await);
    }
    let params = json!({ "name": "request.finished" });
    let (_, refusal) = mcp(&client, "events/stream", params, false).await;
    assert_eq!((&refusal["code"], &refusal["data"]["limit"]), (&json!(-32025), &json!("subscriptions")));
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let _others = Stream::open(&world.client(&theirs).await, "request.finished", Value::Null).await;
}

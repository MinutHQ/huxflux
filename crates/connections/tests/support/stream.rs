use std::time::Duration;

use huxflux_testkit::Client;
use reqwest::{Method, Response};
use serde_json::{Value, json};
use tokio::time::timeout;

use super::{VERSION, official::event_message};

/// An answer over MCP that stays open.
pub(crate) struct Stream {
    response: Response,
    text: String,
}

impl Stream {
    pub(crate) async fn open(client: &Client, method: &str, mut params: Value) -> Self {
        params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(VERSION);
        let message = json!({ "jsonrpc": "2.0", "id": "s", "method": method, "params": params });
        let request = client.request(Method::POST, "/mcp").json(&message);
        let mut request = request.header("mcp-protocol-version", VERSION).header("mcp-method", method);
        if let Some(name) = params["name"].as_str() {
            request = request.header("mcp-name", name);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), 200);
        Self { response, text: String::new() }
    }

    pub(crate) async fn events(client: &Client, params: Value) -> Self {
        Self::open(client, "events/stream", params).await
    }

    /// `None` once the hub has closed it.
    pub(crate) async fn next(&mut self) -> Option<Value> {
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

    /// The next message, which has to be this one, with everything that the standard wants.
    pub(crate) async fn expect(&mut self, what: &str) -> Value {
        let message = self.next().await.unwrap();
        assert_eq!(message["method"], json!(format!("notifications/events/{what}")), "{message}");
        assert_eq!(message["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], json!("s"));
        let name = match what {
            "active" => "EventsActiveNotification",
            "event" => "EventNotification",
            "heartbeat" => "EventsHeartbeatNotification",
            _ => "EventsTerminatedNotification",
        };
        event_message(name, &message);
        message["params"].clone()
    }

    pub(crate) async fn expect_end(&mut self) {
        let last = self.next().await.unwrap();
        assert_eq!(last["result"]["resultType"], json!("complete"), "{last}");
        event_message("StreamEventsResultResponse", &last);
        assert_eq!(self.next().await, None);
    }
}

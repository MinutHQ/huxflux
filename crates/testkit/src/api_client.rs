#![expect(clippy::indexing_slicing, reason = "a missing field gives null, and the test then fails")]

use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde_json::{Value, json};
use tokio::time::timeout;

const SOON: Duration = Duration::from_secs(20);

/// Uses a hub only through its HTTP API.
pub struct Client {
    url: String,
    token: Option<String>,
    http: reqwest::Client,
}

impl Client {
    pub fn new(url: &str, token: Option<String>) -> Self {
        Self::with(reqwest::Client::builder().no_proxy().build().unwrap(), url, token)
    }

    /// With what this client trusts and where it finds names.
    pub fn with(http: reqwest::Client, url: &str, token: Option<String>) -> Self {
        Self { url: url.to_owned(), token, http }
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", self.url));
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    pub async fn send(&self, method: Method, path: &str, content: &Value) -> (StatusCode, Value) {
        let response = self.request(method, path).json(content).send().await.unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        (status, if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap() })
    }

    /// Expects success.
    pub async fn post(&self, path: &str, content: &Value) -> Value {
        let (status, reply) = self.send(Method::POST, path, content).await;
        assert!(status.is_success(), "{path}: {status} {reply}");
        reply
    }

    /// Expects success and returns the event number with the data.
    pub async fn get(&self, path: &str) -> (u64, Value) {
        let (status, mut reply) = self.send(Method::GET, path, &Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{path}: {reply}");
        (reply["seq"].as_u64().unwrap(), reply["data"].take())
    }

    /// Expects a refusal and returns its code.
    pub async fn refused(&self, method: Method, path: &str, content: &Value) -> (u16, String) {
        let (status, reply) = self.send(method, path, content).await;
        (status.as_u16(), reply["error"]["code"].as_str().unwrap_or_else(|| panic!("{path}: {reply}")).into())
    }

    pub async fn follow(&self, query: &str) -> Events {
        self.follow_at(&format!("/v1/events{query}")).await
    }

    pub async fn follow_at(&self, path: &str) -> Events {
        let response = self.request(Method::GET, path).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        Events { response, text: String::new() }
    }

    /// Adds a machine and returns its ID and token.
    pub async fn pair_machine(&self, name: &str) -> (String, String) {
        let code = self.post("/v1/pairing-codes", &json!({ "device": "machine" })).await["code"].take();
        let paired = self.post("/v1/machines/pair", &json!({ "code": code, "name": name })).await;
        let text = |key: &str| paired[key].as_str().unwrap().to_owned();
        (text("id"), text("token"))
    }
}

/// A stream of events.
pub struct Events {
    response: Response,
    text: String,
}

#[derive(Debug, PartialEq)]
pub struct Frame {
    pub id: Option<u64>,
    pub kind: String,
    pub data: Value,
}

impl Events {
    /// `None` when the hub ended the stream.
    pub async fn next(&mut self) -> Option<Frame> {
        timeout(SOON, self.read()).await.expect("an event should arrive")
    }

    /// Like `next`, for as long as it takes.
    pub async fn next_whenever(&mut self) -> Option<Frame> {
        self.read().await
    }

    async fn read(&mut self) -> Option<Frame> {
        loop {
            while let Some((frame, rest)) = self.text.split_once("\n\n") {
                let field = |name: &str| {
                    let start = format!("{name}: ");
                    frame.lines().find_map(|line| line.strip_prefix(&start)).map(ToOwned::to_owned)
                };
                let found = field("event").map(|kind| Frame {
                    id: field("id").map(|id| id.parse().unwrap()),
                    kind,
                    data: serde_json::from_str(&field("data").unwrap()).unwrap(),
                });
                self.text.drain(..self.text.len() - rest.len());
                if found.is_some() {
                    return found;
                }
            }
            let chunk = self.response.chunk().await.ok()??;
            self.text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }

    /// The next `count` events, as their numbers.
    pub async fn ids(&mut self, count: usize) -> Vec<u64> {
        let mut ids = Vec::new();
        while ids.len() < count {
            ids.push(self.next().await.unwrap().id.unwrap());
        }
        ids
    }
}

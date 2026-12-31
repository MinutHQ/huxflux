//! What a client of MCP Events does with webhooks.

use aws_lc_rs::hmac::{HMAC_SHA256, Key, verify};
use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_testkit::Client;
use serde_json::{Value, json};

use super::{World, mcp, official::event_message, receiver::Call};

pub(crate) const FINISHED: &str = "request.finished";
pub(crate) const ASKED: &str = "request.needs_input";

/// The same letter all over, as a secret.
pub(crate) fn secret(letter: u8) -> String {
    format!("whsec_{}", BASE64_STANDARD.encode([letter; 32]))
}

pub(crate) fn wanted(name: &str, url: &str) -> Value {
    json!({ "name": name, "delivery": { "mode": "webhook", "url": url, "secret": secret(1) } })
}

/// The answer, or the error if it was refused.
pub(crate) async fn try_to_subscribe(client: &Client, wanted: Value) -> Value {
    let answer = mcp(client, "events/subscribe", wanted, false).await.1;
    if answer["code"].is_null() {
        event_message("SubscribeEventsResult", &answer);
    }
    answer
}

pub(crate) async fn subscribe(client: &Client, wanted: Value) -> Value {
    let answer = try_to_subscribe(client, wanted).await;
    assert!(answer["id"].is_string(), "{answer}");
    answer
}

pub(crate) fn header<'a>(call: &'a Call, name: &str) -> &'a str {
    call.headers[name].to_str().unwrap()
}

/// As a receiver does it that knows only this secret.
pub(crate) fn is_signed(call: &Call, letter: u8) -> bool {
    let key = Key::new(HMAC_SHA256, &[letter; 32]);
    let (id, time) = (header(call, "webhook-id"), header(call, "webhook-timestamp"));
    let signed = format!("{id}.{time}.{}", call.text);
    header(call, "webhook-signature").split(' ').any(|one| {
        let tag = BASE64_STANDARD.decode(one.strip_prefix("v1,").unwrap()).unwrap();
        verify(&key, signed.as_bytes(), &tag).is_ok()
    })
}

/// Of an event, or a place among them.
pub(crate) fn number(text: &Value) -> u64 {
    text.as_str().unwrap().parse().unwrap()
}

impl World {
    /// How many webhooks there are, and how many messages wait for them.
    pub(crate) async fn hooks(&self) -> (i64, i64) {
        let sql = "SELECT (SELECT count(*) FROM connections_webhooks),
                   (SELECT count(*) FROM connections_webhook_calls)";
        let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
        self.hub.read(move |connection| Ok(connection.query_row(sql, [], read)?)).await
    }

    /// A worker that has finished, and what it was asked.
    pub(crate) async fn finished(&mut self) -> Value {
        let (id, turn) = self.working("Go").await;
        self.finish(turn, "Done").await;
        self.refresh().await;
        json!(id)
    }
}

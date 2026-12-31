//! Events for outside agents, over MCP. The extension is in beta, so everything about it is here.
//! Follows `specification/beta` of the extension, without webhooks. Its address is in the README.

use std::{collections::VecDeque, convert::Infallible, time::Duration};

use axum::{
    Json,
    response::{
        IntoResponse, Response,
        sse::{Event as Frame, Sse},
    },
};
use futures_util::stream::unfold;
use huxflux_kernel::{ConnectionId, Error, ErrorKind, OutsideRequestId, Result};
use huxflux_protocol::Event;
use huxflux_store::{Replay, current_seq, events_after};
use huxflux_tools::{McpRefusal, McpRequest};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    connections_follow::{Desk, NewsOf},
    connections_mcp_http::failed,
    connections_mcp_tasks::time,
};

pub(crate) const EVENTS: &str = "io.modelcontextprotocol/events";

const NOT_FOUND: i64 = -32023;
const FORBIDDEN: i64 = -32024;
const EXHAUSTED: i64 = -32025;
const UNSUPPORTED: i64 = -32026;

const NEXT_POLL_MS: u32 = 5000;
const MOST_EVENTS: usize = 100;
/// What one answer reads from the hub's log, most of which is about others.
const PAGES: usize = 20;
const PAGE: u32 = 500;
const HEARTBEAT_MS: u64 = 30_000;

/// The names are a promise to others. They never change their meaning.
const KINDS: [(&str, &str); 5] = [
    ("request.finished", "A request has ended. Read it to see how."),
    ("request.needs_input", "An agent asks you something about a request."),
    ("project.completed", "A project has reached its goal."),
    ("project.blocked", "A project waits for the user."),
    ("pull_request.opened", "One of your agents has opened a pull request."),
];

fn known() -> Value {
    let text = json!({ "type": "string" });
    let input = json!({ "type": "object", "additionalProperties": false, "properties": {
        "request": { "type": "string", "description": "Only this one" },
    }});
    let kinds = KINDS.map(|(name, description)| {
        let data = if name == "pull_request.opened" {
            json!({ "request": text, "url": text })
        } else {
            json!({ "request": text, "state": text, "title": text })
        };
        json!({
            "name": name, "description": description, "delivery": ["poll", "push"], "inputSchema": input,
            "payloadSchema": { "type": "object", "properties": data },
        })
    });
    json!({ "events": kinds, "ttlMs": 0, "cacheScope": "private" })
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Only {
    request: Option<OutsideRequestId>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Subscription {
    name: String,
    #[serde(default)]
    arguments: Only,
    cursor: Option<String>,
    max_age_ms: Option<i64>,
    max_events: Option<usize>,
    heartbeat_ms: Option<u64>,
}

pub(crate) async fn serve(
    desk: &Desk,
    me: ConnectionId,
    request: &McpRequest,
) -> Result<Response, McpRefusal> {
    let is_stream = match request.method.as_str() {
        "events/list" => return Ok(Json(request.answer(known())).into_response()),
        "events/poll" => false,
        "events/stream" => true,
        "events/subscribe" | "events/unsubscribe" => {
            let data = json!({ "feature": "deliveryMode", "value": "webhook" });
            return Err(request.refuse(UNSUPPORTED, "This hub sends no webhooks for events.", Some(data)));
        }
        _ => return Err(request.unknown_method()),
    };
    let wanted: Subscription = serde_json::from_value(request.params.clone())
        .map_err(|error| request.invalid(&format!("The subscription is wrong: {error}")))?;
    if !KINDS.iter().any(|(name, _)| *name == wanted.name) {
        return Err(request.refuse(NOT_FOUND, "There is no such event.", Some(json!({ "kind": "event" }))));
    }
    let cursor = wanted.cursor.as_deref().map(str::parse::<u64>).transpose();
    let cursor = cursor.map_err(|_| request.invalid("The cursor is wrong."))?;
    if is_stream {
        stream(desk, me, request, wanted, cursor).await
    } else {
        poll(desk, me, request, wanted, cursor).await
    }
}

struct Batch {
    events: Vec<Event>,
    cursor: u64,
    truncated: bool,
    has_more: bool,
}

/// What happened after `cursor`, for this connection only. Without one, nothing yet.
fn batch(
    connection: &Connection,
    me: ConnectionId,
    wanted: &Subscription,
    cursor: Option<u64>,
    now_ms: i64,
) -> Result<Batch> {
    let topic = format!("connection:{me}");
    let newest = current_seq(connection)?;
    let start = cursor.unwrap_or(newest);
    let mut batch = Batch { events: Vec::new(), cursor: start, truncated: false, has_more: false };
    let most = wanted.max_events.unwrap_or(MOST_EVENTS).clamp(1, MOST_EVENTS);
    let since_ms = wanted.max_age_ms.map_or(i64::MIN, |age| now_ms.saturating_sub(age));
    let only = wanted.arguments.request.map(|id| json!(id));
    for _ in 0..PAGES {
        let Replay::Events(events) = events_after(connection, batch.cursor, PAGE)? else {
            return Ok(Batch { cursor: newest, truncated: true, ..batch });
        };
        let is_all = events.len() < PAGE as usize;
        for event in events {
            batch.cursor = event.seq;
            if event.topic != topic || event.kind != wanted.name {
                continue;
            }
            if only.as_ref().is_some_and(|only| event.data.get("request") != Some(only)) {
                continue;
            }
            if event.at_ms < since_ms {
                batch.truncated = true;
                continue;
            }
            batch.events.push(event);
            if batch.events.len() >= most {
                batch.has_more = batch.cursor < newest;
                return Ok(batch);
            }
        }
        if is_all {
            return Ok(batch);
        }
    }
    batch.has_more = true;
    Ok(batch)
}

fn described(event: &Event) -> Value {
    json!({
        "eventId": event.seq.to_string(), "name": event.kind, "timestamp": time(event.at_ms), "data": event.data,
    })
}

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

async fn poll(
    desk: &Desk,
    me: ConnectionId,
    request: &McpRequest,
    wanted: Subscription,
    cursor: Option<u64>,
) -> Result<Response, McpRefusal> {
    let read = desk.read(me, move |connection| batch(connection, me, &wanted, cursor, now_ms())).await;
    let batch = read.map_err(|error| refuse(request, &error))?;
    Ok(Json(request.answer(json!({
        "events": batch.events.iter().map(described).collect::<Vec<_>>(),
        "cursor": batch.cursor.to_string(),
        "truncated": batch.truncated,
        "hasMore": batch.has_more,
        "nextPollMs": NEXT_POLL_MS,
    })))
    .into_response())
}

fn refuse(request: &McpRequest, error: &Error) -> McpRefusal {
    match error.kind() {
        ErrorKind::Denied => request.refuse(FORBIDDEN, error.message(), None),
        ErrorKind::Limited => {
            request.refuse(EXHAUSTED, error.message(), Some(json!({ "limit": "subscriptions" })))
        }
        _ => failed(request, error),
    }
}

async fn stream(
    desk: &Desk,
    me: ConnectionId,
    request: &McpRequest,
    wanted: Subscription,
    cursor: Option<u64>,
) -> Result<Response, McpRefusal> {
    let heartbeat_ms = wanted.heartbeat_ms.unwrap_or(HEARTBEAT_MS).clamp(1000, 60_000);
    // Before reading, so that nothing falls in between.
    let news = NewsOf::new(desk, me).map_err(|error| refuse(request, &error))?;
    let mut push = Push {
        desk: desk.clone(),
        me,
        id: request.id.clone(),
        wanted,
        cursor,
        heartbeat: Duration::from_millis(heartbeat_ms),
        news,
        ready: VecDeque::new(),
        is_over: false,
        is_behind: true,
    };
    push.look(true).await.map_err(|error| refuse(request, &error))?;
    let frames = unfold(push, async |mut push| {
        let message = push.next().await?;
        Some((Ok::<_, Infallible>(Frame::default().data(message.to_string())), push))
    });
    Ok(Sse::new(frames).into_response())
}

/// One subscription. It reads only as fast as its client does.
struct Push {
    desk: Desk,
    me: ConnectionId,
    id: Value,
    wanted: Subscription,
    cursor: Option<u64>,
    heartbeat: Duration,
    news: NewsOf,
    ready: VecDeque<Value>,
    is_over: bool,
    is_behind: bool,
}

impl Push {
    fn say(&mut self, what: &str, mut params: Value) {
        if let Some(params) = params.as_object_mut() {
            params.insert("_meta".into(), json!({ "io.modelcontextprotocol/subscriptionId": self.id }));
        }
        let method = format!("notifications/events/{what}");
        self.ready.push_back(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn cursor(&self) -> Value {
        json!(self.cursor.map(|cursor| cursor.to_string()))
    }

    async fn look(&mut self, is_first: bool) -> Result<()> {
        let (me, wanted, cursor) = (self.me, self.wanted.clone(), self.cursor);
        let read = self.desk.read(me, move |connection| batch(connection, me, &wanted, cursor, now_ms()));
        let batch = read.await?;
        if is_first || batch.truncated {
            let start = cursor.filter(|_| !batch.truncated).unwrap_or(batch.cursor);
            let heartbeat = u64::try_from(self.heartbeat.as_millis()).unwrap_or(HEARTBEAT_MS);
            let active = json!({
                "cursor": start.to_string(), "truncated": batch.truncated, "heartbeatMs": heartbeat,
            });
            self.say("active", active);
        }
        for event in &batch.events {
            let mut said = described(event);
            if let Some(said) = said.as_object_mut() {
                said.insert("cursor".into(), json!(event.seq.to_string()));
            }
            self.say("event", said);
        }
        self.cursor = Some(batch.cursor);
        self.is_behind = batch.has_more;
        Ok(())
    }

    /// The last thing on the stream, after why it ends.
    fn end(&mut self, error: Option<&Error>) {
        if let Some(error) = error {
            let error = json!({ "code": FORBIDDEN, "message": error.message() });
            self.say("terminated", json!({ "error": error }));
        }
        let meta = json!({ "io.modelcontextprotocol/subscriptionId": self.id });
        let result = json!({ "resultType": "complete", "_meta": meta });
        self.ready.push_back(json!({ "jsonrpc": "2.0", "id": self.id, "result": result }));
        self.is_over = true;
    }

    async fn next(&mut self) -> Option<Value> {
        while self.ready.is_empty() && !self.is_over {
            let mut is_quiet = false;
            let mut goes_on = true;
            if !self.is_behind {
                match timeout(self.heartbeat, self.news.wait()).await {
                    Ok(more) => goes_on = more,
                    Err(_) => is_quiet = true,
                }
            }
            // Also when nothing more will come, because the reason can be that the key was taken back.
            match self.look(false).await {
                Err(error) if error.kind() == ErrorKind::Denied => self.end(Some(&error)),
                Err(error) => {
                    tracing::error!("events for an outside agent ended: {error}");
                    self.end(None);
                }
                Ok(()) if !goes_on => self.end(None),
                Ok(()) if is_quiet && self.ready.is_empty() => {
                    self.say("heartbeat", json!({ "cursor": self.cursor() }));
                }
                Ok(()) => {}
            }
        }
        self.ready.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subscription_names_an_event_and_at_most_one_request() {
        let read = |value: Value| serde_json::from_value::<Subscription>(value);
        let id = OutsideRequestId::generate();
        let one = json!({ "name": "x", "arguments": { "request": id }, "cursor": null, "_meta": {} });
        assert_eq!(read(one).ok().unwrap().arguments.request, Some(id));
        assert!(read(json!({ "name": "x", "arguments": { "agent": "y" } })).is_err());
        assert!(read(json!({ "arguments": {} })).is_err());
    }

    #[test]
    fn every_event_says_how_it_is_delivered() {
        let known = known();
        assert_eq!(known["events"].as_array().unwrap().len(), KINDS.len());
        assert_eq!(known["events"][0]["delivery"], json!(["poll", "push"]));
    }
}

//! Events for outside agents, over MCP. The extension is in beta, and can still change.
//! Follows `specification/beta` of the extension at commit 537c03d. Its address is in the README.

use std::num::{NonZeroU64, NonZeroUsize};

use axum::{
    Json,
    response::{IntoResponse, Response},
};
use huxflux_access::OutsideAgent;
use huxflux_kernel::{Error, ErrorKind, OutsideRequestId, Result};
use huxflux_tools::{McpRefusal, McpRequest};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    connections_events::{Interest, KNOWN, Known, batch, check, described, known},
    connections_follow::{Desk, MOST_SUBSCRIPTIONS},
    connections_mcp_events_stream::stream,
    connections_mcp_http::failed,
    connections_mcp_webhooks as webhooks,
};

pub(crate) const EVENTS: &str = "io.modelcontextprotocol/events";

pub(crate) const NOT_FOUND: i64 = -32023;
pub(crate) const FORBIDDEN: i64 = -32024;
const EXHAUSTED: i64 = -32025;
pub(crate) const UNSUPPORTED: i64 = -32026;

const NEXT_POLL_MS: u32 = 5000;
const MOST_EVENTS: usize = 100;

/// Webhooks only for those that have an address the user approved.
fn listed(has_addresses: bool) -> Value {
    let ways: &[_] = if has_addresses { &["poll", "push", "webhook"] } else { &["poll", "push"] };
    let input = json!({ "type": "object", "additionalProperties": false, "properties": {
        "request": { "type": "string", "description": "Only this one" },
    }});
    let shown = |one: &Known| {
        json!({
            "name": one.name, "description": one.description, "delivery": ways,
            "inputSchema": input, "payloadSchema": one.payload_schema(),
        })
    };
    json!({ "events": KNOWN.iter().map(shown).collect::<Vec<_>>(), "ttlMs": 0, "cacheScope": "private" })
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Only {
    pub(crate) request: Option<OutsideRequestId>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    name: String,
    #[serde(default)]
    arguments: Only,
    cursor: Option<String>,
    max_age_ms: Option<u64>,
    max_events: Option<NonZeroUsize>,
    heartbeat_ms: Option<NonZeroU64>,
}

/// A subscription that this client may have, for as long as it asks or listens.
pub(crate) struct Wanted {
    pub(crate) interest: Interest,
    pub(crate) cursor: Option<u64>,
    /// Counts from the start of the subscription, so that nothing gets too old while the client reads.
    pub(crate) since_ms: Option<i64>,
}

pub(crate) async fn serve(
    desk: &Desk,
    me: &OutsideAgent,
    request: &McpRequest,
) -> Result<Response, McpRefusal> {
    let is_stream = match request.method.as_str() {
        "events/list" => {
            return Ok(Json(request.answer(listed(!me.rights.callbacks.is_empty()))).into_response());
        }
        "events/poll" => false,
        "events/stream" => true,
        "events/subscribe" => {
            return Ok(Json(request.answer(webhooks::add(desk, me.id, request).await?)).into_response());
        }
        "events/unsubscribe" => {
            return Ok(Json(request.answer(webhooks::remove(desk, me.id, request).await?)).into_response());
        }
        _ => return Err(request.unknown_method()),
    };
    let asked: Asked = read(request)?;
    existing(&asked.name, request)?;
    let interest = Interest { connection: me.id, name: asked.name, request: asked.arguments.request };
    let cursor = cursor(asked.cursor.as_deref(), request)?;
    let now_ms = desk.web.store.clock.now().as_millisecond();
    let since_ms = asked.max_age_ms.map(|age| now_ms.saturating_sub_unsigned(age));
    let wanted = Wanted { interest, cursor, since_ms };
    let answer = if is_stream {
        stream(desk, request.id.clone(), wanted, asked.heartbeat_ms).await
    } else {
        poll(desk, request, wanted, asked.max_events).await
    };
    answer.map_err(|error| refuse(request, &error))
}

pub(crate) fn read<T: for<'a> Deserialize<'a>>(request: &McpRequest) -> Result<T, McpRefusal> {
    let wrong = |error| request.invalid(&format!("The subscription is wrong: {error}"));
    serde_json::from_value(request.params.clone()).map_err(wrong)
}

pub(crate) fn cursor(cursor: Option<&str>, request: &McpRequest) -> Result<Option<u64>, McpRefusal> {
    cursor.map(str::parse).transpose().map_err(|_| request.invalid("The cursor is wrong."))
}

pub(crate) fn existing(name: &str, request: &McpRequest) -> Result<(), McpRefusal> {
    let missing = || request.refuse(NOT_FOUND, "There is no such event.", Some(json!({ "kind": "event" })));
    known(name).map(|_| ()).ok_or_else(missing)
}

async fn poll(
    desk: &Desk,
    request: &McpRequest,
    wanted: Wanted,
    most: Option<NonZeroUsize>,
) -> Result<Response> {
    let Wanted { interest, cursor, since_ms } = wanted;
    let most = most.map_or(MOST_EVENTS, NonZeroUsize::get).min(MOST_EVENTS);
    let read = desk.read(interest.connection, move |connection| {
        check(connection, &interest)?;
        batch(connection, &interest, cursor, since_ms, most)
    });
    let batch = read.await?;
    Ok(Json(request.answer(json!({
        "events": batch.events.iter().map(described).collect::<Vec<_>>(),
        "cursor": batch.cursor.to_string(),
        "truncated": batch.truncated,
        "hasMore": batch.has_more,
        "nextPollMs": NEXT_POLL_MS,
    })))
    .into_response())
}

pub(crate) fn refuse(request: &McpRequest, error: &Error) -> McpRefusal {
    match error.kind() {
        ErrorKind::Denied => request.refuse(FORBIDDEN, error.message(), None),
        ErrorKind::Limited => {
            let data = json!({ "limit": "subscriptions", "max": MOST_SUBSCRIPTIONS });
            request.refuse(EXHAUSTED, error.message(), Some(data))
        }
        _ => failed(request, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subscription_names_an_event_and_at_most_one_request() {
        let read = |value: Value| serde_json::from_value::<Asked>(value);
        let id = OutsideRequestId::generate();
        let one = json!({ "name": "x", "arguments": { "request": id }, "cursor": null, "_meta": {} });
        assert_eq!(read(one).ok().unwrap().arguments.request, Some(id));
        for wrong in [
            json!({ "arguments": {} }),
            json!({ "name": "x", "arguments": { "agent": "y" } }),
            json!({ "name": "x", "maxAgeMs": -1 }),
            json!({ "name": "x", "maxEvents": 0 }),
            json!({ "name": "x", "heartbeatMs": 0 }),
        ] {
            assert!(read(wrong.clone()).is_err(), "{wrong}");
        }
    }
}

//! Events over a connection that stays open.

use std::{collections::VecDeque, convert::Infallible, num::NonZeroU64, time::Duration};

use axum::response::{
    IntoResponse, Response,
    sse::{Event as Frame, Sse},
};
use futures_util::stream::unfold;
use huxflux_kernel::{Error, ErrorKind, Result};
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};

use crate::{
    connections_events::{batch, check, described},
    connections_follow::{Desk, Held, NewsOf},
    connections_mcp_events::{FORBIDDEN, Wanted},
};

const MOST_AT_ONCE: usize = 100;
const HEARTBEAT_MS: u64 = 30_000;

pub(crate) const SUBSCRIPTION: &str = "io.modelcontextprotocol/subscriptionId";

/// The last message on a stream that the hub ends.
pub(crate) fn ended(id: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": { "resultType": "complete", "_meta": { SUBSCRIPTION: id } } })
}

pub(crate) fn notification(id: &Value, method: &str, mut params: Value) -> Value {
    if let Some(params) = params.as_object_mut() {
        params.insert("_meta".into(), json!({ SUBSCRIPTION: id }));
    }
    json!({ "jsonrpc": "2.0", "method": format!("notifications/{method}"), "params": params })
}

pub(crate) async fn stream(
    desk: &Desk,
    id: Value,
    wanted: Wanted,
    heartbeat_ms: Option<NonZeroU64>,
) -> Result<Response> {
    let heartbeat_ms = heartbeat_ms.map_or(HEARTBEAT_MS, NonZeroU64::get).clamp(1000, 60_000);
    // Before reading, so that nothing falls in between.
    let news = NewsOf::new(desk, wanted.interest.connection, Held::Subscription)?;
    let mut push = Push {
        desk: desk.clone(),
        id,
        wanted,
        heartbeat_ms,
        news,
        ready: VecDeque::new(),
        said_at: Instant::now(),
        is_over: false,
        is_behind: true,
    };
    push.look(true).await?;
    let frames = unfold(push, async |mut push| {
        let message = push.next().await?;
        Some((Ok::<_, Infallible>(Frame::default().data(message.to_string())), push))
    });
    Ok(Sse::new(frames).into_response())
}

/// One subscription. It reads only as fast as its client does.
struct Push {
    desk: Desk,
    id: Value,
    wanted: Wanted,
    heartbeat_ms: u64,
    news: NewsOf,
    ready: VecDeque<Value>,
    said_at: Instant,
    is_over: bool,
    is_behind: bool,
}

impl Push {
    fn say(&mut self, what: &str, params: Value) {
        self.ready.push_back(notification(&self.id, &format!("events/{what}"), params));
    }

    async fn look(&mut self, is_first: bool) -> Result<()> {
        let (interest, cursor, since_ms) =
            (self.wanted.interest.clone(), self.wanted.cursor, self.wanted.since_ms);
        let read = self.desk.read(interest.connection, move |connection| {
            check(connection, &interest)?;
            batch(connection, &interest, cursor, since_ms, MOST_AT_ONCE)
        });
        let batch = read.await?;
        if is_first || batch.truncated {
            let active = json!({
                "cursor": batch.start.to_string(), "truncated": batch.truncated,
                "heartbeatMs": self.heartbeat_ms,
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
        self.wanted.cursor = Some(batch.cursor);
        self.is_behind = batch.has_more;
        Ok(())
    }

    /// The last thing on the stream, after why it ends.
    fn end(&mut self, error: Option<&Error>) {
        if let Some(error) = error {
            let error = json!({ "code": FORBIDDEN, "message": error.message() });
            self.say("terminated", json!({ "error": error }));
        }
        self.ready.push_back(ended(&self.id));
        self.is_over = true;
    }

    async fn next(&mut self) -> Option<Value> {
        while self.ready.is_empty() && !self.is_over {
            let mut is_quiet = false;
            let mut goes_on = true;
            if !self.is_behind {
                // Since the last message, because news that isn't for this client says nothing to it.
                let until = self.said_at + Duration::from_millis(self.heartbeat_ms);
                match timeout_at(until, self.news.wait()).await {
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
                    let cursor = self.wanted.cursor.map(|cursor| cursor.to_string());
                    self.say("heartbeat", json!({ "cursor": cursor }));
                }
                Ok(()) => {}
            }
        }
        self.said_at = Instant::now();
        self.ready.pop_front()
    }
}

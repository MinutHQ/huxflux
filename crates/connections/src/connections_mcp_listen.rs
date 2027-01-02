//! `subscriptions/listen` over MCP: tells how tasks stand as soon as that changes, so that nobody has to keep asking.
//! Follows specification 2026-07-28 of MCP and of its Tasks extension.

use std::{
    collections::{BTreeMap, VecDeque},
    convert::Infallible,
    time::Duration,
};

use axum::response::{
    IntoResponse, Response,
    sse::{Event as Frame, KeepAlive, Sse},
};
use futures_util::stream::unfold;
use huxflux_kernel::{ConnectionId, ErrorKind, OutsideRequestId, Result};
use huxflux_tools::{McpRefusal, McpRequest};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    connections_follow::{Desk, Held, NewsOf},
    connections_mcp_events::refuse,
    connections_mcp_events_stream::{ended, notification},
    connections_mcp_http::needs,
    connections_mcp_tasks::{TASKS, get, has_ended},
};

const MOST_TASKS: usize = 100;
/// Long quiet times are usual, and some proxies close a connection on which nothing happens.
const SIGN_OF_LIFE: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wanted {
    task_ids: Option<Vec<String>>,
}

pub(crate) async fn listen(
    desk: &Desk,
    me: ConnectionId,
    request: &McpRequest,
) -> Result<Response, McpRefusal> {
    let wanted = request.params.get("notifications").cloned().unwrap_or_default();
    let wrong = |error| request.invalid(&format!("`notifications` is wrong: {error}"));
    let Wanted { task_ids } = serde_json::from_value(wanted).map_err(wrong)?;
    if task_ids.is_some() {
        needs(request, TASKS)?;
    }
    let ids = task_ids.unwrap_or_default();
    if ids.len() > MOST_TASKS {
        return Err(request.invalid(&format!("You can follow {MOST_TASKS} tasks at once.")));
    }
    let open = open(desk, me, request.id.clone(), ids).await;
    open.map_err(|error| refuse(request, &error))
}

async fn open(desk: &Desk, me: ConnectionId, id: Value, ids: Vec<String>) -> Result<Response> {
    // Before reading, so that nothing falls in between.
    let news = NewsOf::new(desk, me, Held::Subscription)?;
    let found = desk.read(me, move |connection| known(connection, me, &ids)).await?;
    let mut listening =
        Listening { desk: desk.clone(), me, id, news, tasks: BTreeMap::new(), ready: VecDeque::new() };
    // The others seem not to exist, and asking for something else is no mistake.
    let agreed: Vec<_> = found.keys().collect();
    let agreed = if agreed.is_empty() { json!({}) } else { json!({ "taskIds": agreed }) };
    listening.say("subscriptions/acknowledged", json!({ "notifications": agreed }));
    // Also how they stand now, because that can be new to the client.
    listening.take(found);
    let frames = unfold(Some(listening), async |listening| {
        let mut listening = listening?;
        let message = listening.next().await;
        let is_last = message.get("result").is_some();
        let frame = Ok::<_, Infallible>(Frame::default().data(message.to_string()));
        Some((frame, (!is_last).then_some(listening)))
    });
    Ok(Sse::new(frames).keep_alive(KeepAlive::new().interval(SIGN_OF_LIFE)).into_response())
}

type Tasks = BTreeMap<OutsideRequestId, Value>;

fn known(connection: &Connection, me: ConnectionId, ids: &[String]) -> Result<Tasks> {
    let mut found = BTreeMap::new();
    for id in ids.iter().filter_map(|id| id.parse().ok()) {
        match get(connection, me, id) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            task => drop(found.insert(id, task?)),
        }
    }
    Ok(found)
}

struct Listening {
    desk: Desk,
    me: ConnectionId,
    id: Value,
    news: NewsOf,
    /// As the client knows them.
    tasks: Tasks,
    ready: VecDeque<Value>,
}

impl Listening {
    fn say(&mut self, what: &str, params: Value) {
        self.ready.push_back(notification(&self.id, what, params));
    }

    fn take(&mut self, now: Tasks) {
        for (id, task) in now {
            if self.tasks.get(&id) != Some(&task) {
                self.say("tasks", task.clone());
                self.tasks.insert(id, task);
            }
        }
    }

    async fn next(&mut self) -> Value {
        loop {
            if let Some(message) = self.ready.pop_front() {
                return message;
            }
            // What has ended stays as it is.
            let open: Vec<_> =
                self.tasks.iter().filter(|(_, task)| !has_ended(task)).map(|(id, _)| *id).collect();
            if open.is_empty() || !self.news.wait().await {
                return ended(&self.id);
            }
            let me = self.me;
            let read = self.desk.read(me, move |connection| {
                open.into_iter().map(|id| Ok((id, get(connection, me, id)?))).collect::<Result<Tasks>>()
            });
            match read.await {
                Ok(now) => self.take(now),
                Err(error) => {
                    if error.kind() != ErrorKind::Denied {
                        tracing::error!("following tasks for an outside agent ended: {error}");
                    }
                    return ended(&self.id);
                }
            }
        }
    }
}

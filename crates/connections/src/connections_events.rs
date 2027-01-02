//! What outside agents can hear about, and how it is read from the hub's log.

use huxflux_kernel::{ConnectionId, Error, ErrorKind, OutsideRequestId, Result};
use huxflux_protocol::Event;
use huxflux_store::{Replay, current_seq, events_about};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{connections_mcp_tasks::time, connections_queries::find, connections_told::TOLD};

/// What one look reads from the hub's log. A client that is further behind asks again.
const PAGES: usize = 20;
const PAGE: u32 = 500;

pub(crate) struct Known {
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    /// Nothing else is ever told. Texts of chats and comments have to be read with the usual access.
    pub(crate) fields: &'static [&'static str],
}

const REQUEST: &[&str] = &["request", "state"];
const PULL: &[&str] = &["request", "url"];
const VERSION: &[&str] = &["request", "artifact", "version"];
const COMMENT: &[&str] = &["request", "artifact", "comment"];

/// The names are a promise to others. They never change their meaning.
pub(crate) const KNOWN: &[Known] = &[
    Known {
        name: "request.finished",
        description: "A request has ended. Read it to see how.",
        fields: REQUEST,
    },
    Known {
        name: "request.needs_input",
        description: "An agent asks you something about a request. Read it to answer.",
        fields: REQUEST,
    },
    Known { name: "project.completed", description: "A project has reached its goal.", fields: REQUEST },
    Known {
        name: "project.blocked",
        description: "A project waits for the user of the hub.",
        fields: REQUEST,
    },
    Known {
        name: "pull_request.opened",
        description: "One of your agents has opened a pull request.",
        fields: PULL,
    },
    Known {
        name: "pull_request.merged",
        description: "A pull request of your agents was merged.",
        fields: PULL,
    },
    Known {
        name: "pull_request.closed",
        description: "A pull request of your agents was closed without merging it.",
        fields: PULL,
    },
    Known {
        name: "pull_request.checks_passed",
        description: "All checks of the newest commit of a pull request have passed.",
        fields: PULL,
    },
    Known {
        name: "pull_request.checks_failed",
        description: "A check of the newest commit of a pull request has failed.",
        fields: PULL,
    },
    Known {
        name: "message.sent",
        description: "An agent has said something about a request. Read the request to see it.",
        fields: &["request"],
    },
    Known {
        name: "artifact.published",
        description: "One of your agents has made an artifact, or there is a new version of it.",
        fields: VERSION,
    },
    Known {
        name: "artifact.commented",
        description: "Someone has commented on an artifact of your agents.",
        fields: COMMENT,
    },
];

pub(crate) fn known(name: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|one| one.name == name)
}

impl Known {
    pub(crate) fn payload_schema(&self) -> Value {
        let of = |field: &str| if field == "version" { "integer" } else { "string" };
        let fields: Map<_, _> =
            self.fields.iter().map(|field| ((*field).to_owned(), json!({ "type": of(field) }))).collect();
        json!({ "type": "object", "properties": fields, "required": ["request"] })
    }

    /// What is said about one, without what isn't known.
    pub(crate) fn told(&self, event: &Event) -> Value {
        let known = |field: &&str| Some(((*field).to_owned(), event.data.get(field)?.clone()));
        let fields = self.fields.iter().filter_map(known).filter(|(_, value)| !value.is_null());
        Value::Object(fields.collect())
    }
}

/// Others can't see these events.
pub(crate) fn topic_of(connection: ConnectionId) -> String {
    format!("connection:{connection}")
}

/// What was told, as its own event. In the hub's log these have a name of their own, because apps follow that too and
/// know some of the same names for other things.
pub(crate) fn as_told(event: Event) -> Option<Event> {
    let Told { name: kind, data } = serde_json::from_value(event.data).ok().filter(|_| event.kind == TOLD)?;
    Some(Event { kind, data, ..event })
}

#[derive(Deserialize)]
struct Told {
    name: String,
    data: Value,
}

/// As it is told, without the cursor.
pub(crate) fn described(event: &Event) -> Value {
    json!({
        "eventId": event.seq.to_string(), "name": event.kind, "timestamp": time(event.at_ms),
        "data": known(&event.kind).map(|known| known.told(event)).unwrap_or_default(),
    })
}

/// It can listen only for its own work. A request of another one seems not to exist.
pub(crate) fn check(connection: &Connection, interest: &Interest) -> Result<()> {
    match interest.request.map(|id| find(connection, interest.connection, id)).transpose() {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            Err(Error::denied("request_not_found", error.message().to_owned()))
        }
        found => found.map(|_| ()),
    }
}

/// What someone listens for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Interest {
    pub(crate) connection: ConnectionId,
    pub(crate) name: String,
    /// Only this one.
    pub(crate) request: Option<OutsideRequestId>,
}

impl Interest {
    pub(crate) fn includes(&self, event: &Event) -> bool {
        event.kind == self.name
            && event.topic == topic_of(self.connection)
            && self.request.is_none_or(|only| event.data.get("request") == Some(&json!(only)))
    }
}

pub(crate) struct Batch {
    pub(crate) events: Vec<Event>,
    /// Where these begin, after everything that was skipped.
    pub(crate) start: u64,
    /// Everything up to here was looked at.
    pub(crate) cursor: u64,
    /// Some that the client hasn't seen are missing.
    pub(crate) truncated: bool,
    pub(crate) has_more: bool,
}

/// What happened after `cursor`, and not before `since_ms`. Without a cursor, nothing yet.
pub(crate) fn batch(
    connection: &Connection,
    interest: &Interest,
    cursor: Option<u64>,
    since_ms: Option<i64>,
    most: usize,
) -> Result<Batch> {
    let newest = current_seq(connection)?;
    let start = cursor.unwrap_or(newest);
    let mut batch = Batch { events: Vec::new(), start, cursor: start, truncated: false, has_more: false };
    let topic = topic_of(interest.connection);
    for _ in 0..PAGES {
        let Replay::Events(events) = events_about(connection, &topic, batch.cursor, PAGE)? else {
            return Ok(Batch { start: newest, cursor: newest, truncated: true, ..batch });
        };
        let is_all = events.len() < PAGE as usize;
        for event in events {
            batch.cursor = event.seq;
            let Some(event) = as_told(event).filter(|event| interest.includes(event)) else { continue };
            if since_ms.is_some_and(|since_ms| event.at_ms < since_ms) && batch.events.is_empty() {
                (batch.start, batch.truncated) = (event.seq, true);
                continue;
            }
            batch.events.push(event);
            if batch.events.len() >= most {
                batch.has_more = batch.cursor < newest;
                return Ok(batch);
            }
        }
        if is_all {
            batch.cursor = newest;
            return Ok(batch);
        }
    }
    batch.has_more = true;
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(connection: ConnectionId, kind: &str, data: Value) -> Event {
        Event {
            seq: 1,
            at_ms: 0,
            topic: format!("connection:{connection}"),
            kind: kind.into(),
            actor: None,
            data,
        }
    }

    #[test]
    fn only_what_was_promised_is_told() {
        let me = ConnectionId::generate();
        let data = json!({ "request": "r", "state": "failed", "title": "Secret plan", "text": "hi" });
        let told = known("request.finished").unwrap().told(&event(me, "request.finished", data));
        assert_eq!(told, json!({ "request": "r", "state": "failed" }));
        let data = json!({ "request": "r", "url": null });
        let told = known("pull_request.opened").unwrap().told(&event(me, "pull_request.opened", data));
        assert_eq!(told, json!({ "request": "r" }), "the schema promises a text");
        assert!(known("request.changed").is_none() && known("connection.changed").is_none());
    }

    #[test]
    fn only_what_was_told_is_read_from_the_log() {
        let (me, data) = (ConnectionId::generate(), json!({ "request": "r" }));
        let told = as_told(event(me, TOLD, json!({ "name": "message.sent", "data": data }))).unwrap();
        assert_eq!((told.kind.as_str(), told.data), ("message.sent", data.clone()));
        assert!(as_told(event(me, "message.sent", data)).is_none(), "that is about an agent");
    }

    #[test]
    fn an_interest_is_in_one_kind_of_ones_own() {
        let (me, request) = (ConnectionId::generate(), OutsideRequestId::generate());
        let all = Interest { connection: me, name: "request.finished".into(), request: None };
        let one = Interest { request: Some(request), ..all.clone() };
        let own = event(me, "request.finished", json!({ "request": request }));
        let other = event(me, "request.finished", json!({ "request": OutsideRequestId::generate() }));
        assert!(all.includes(&own) && all.includes(&other) && one.includes(&own) && !one.includes(&other));
        assert!(!all.includes(&event(me, "request.changed", json!({}))));
        assert!(!all.includes(&event(ConnectionId::generate(), "request.finished", json!({}))));
    }
}

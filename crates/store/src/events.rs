use huxflux_kernel::{Error, Result};
use huxflux_protocol::Event;
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::writer::Tx;

/// What can happen in one feature: an enum with the name of each event as `type` and its content as `data`.
///
/// The hub puts all of them into the description of its API, which the apps are made from.
pub trait Happened: Serialize {}

/// Only tests write one out. Everything else uses `new`, so that apps know what comes.
#[derive(Clone, Debug)]
pub struct NewEvent {
    pub topic: String,
    pub kind: String,
    pub actor: Option<String>,
    pub data: Value,
}

impl NewEvent {
    pub fn new(topic: impl Into<String>, actor: Option<String>, happened: &impl Happened) -> Result<Self> {
        let Tagged { kind, data } = serde_json::from_value(serde_json::to_value(happened)?)?;
        Ok(Self { topic: topic.into(), kind, actor, data })
    }
}

#[derive(Deserialize)]
struct Tagged {
    #[serde(rename = "type")]
    kind: String,
    data: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Replay {
    /// The events it missed, oldest first. Empty when it is up to date.
    Events(Vec<Event>),
    /// Some of the events it missed are gone, so it must load its data again.
    Reset,
}

pub(crate) fn insert(connection: &Connection, now: Timestamp, new: NewEvent) -> Result<Event> {
    let NewEvent { topic, kind, actor, data } = new;
    let at_ms = now.as_millisecond();
    // With `RETURNING`, SQLite would prepare to undo every single one.
    let seq = connection
        .prepare_cached("INSERT INTO events (at_ms, topic, kind, actor, data) VALUES (?1, ?2, ?3, ?4, ?5)")?
        .insert(params![at_ms, topic, kind, actor, data.to_string()])?;
    let seq = u64::try_from(seq).map_err(Error::internal)?;
    Ok(Event { seq, at_ms, topic, kind, actor, data })
}

/// The number of the newest event in this snapshot, even if that event has been pruned.
pub fn current_seq(connection: &Connection) -> Result<u64> {
    let seq = connection
        .prepare_cached("SELECT seq FROM sqlite_sequence WHERE name = 'events'")?
        .query_row([], |row| row.get(0))
        .optional()?;
    Ok(seq.unwrap_or(0))
}

/// When something happened last, or now if nobody knows.
pub fn last_event_ms(connection: &Connection) -> Result<i64> {
    let sql = "SELECT coalesce(
        (SELECT at_ms FROM events ORDER BY seq DESC LIMIT 1), CAST(unixepoch('subsec') * 1000 AS INTEGER))";
    Ok(connection.prepare_cached(sql)?.query_row([], |row| row.get(0))?)
}

/// The number that the next event of this transaction gets. Save it with what that event is about, and a client that
/// has seen everything up to some number has seen this if it isn't larger.
pub fn next_seq(connection: &Connection) -> Result<u64> {
    Ok(current_seq(connection)? + 1)
}

/// In one transaction with a change, it tells whether that change is based on everything so far.
pub fn events_after(connection: &Connection, seen: u64, limit: u32) -> Result<Replay> {
    read(connection, None, seen, limit)
}

/// Those about one thing only, without reading the content of the others.
pub fn events_about(connection: &Connection, topic: &str, seen: u64, limit: u32) -> Result<Replay> {
    read(connection, Some(topic), seen, limit)
}

fn read(connection: &Connection, topic: Option<&str>, seen: u64, limit: u32) -> Result<Replay> {
    let newest = current_seq(connection)?;
    if seen == newest {
        return Ok(Replay::Events(Vec::new()));
    }
    let oldest: Option<u64> = connection.query_row("SELECT min(seq) FROM events", [], |row| row.get(0))?;
    // `seen > newest` means the client followed another database, such as before a restore.
    if seen > newest || oldest.is_none_or(|oldest| oldest > seen + 1) {
        return Ok(Replay::Reset);
    }
    let mut statement = connection.prepare_cached(
        "SELECT seq, at_ms, topic, kind, actor, data FROM events
         WHERE seq > ?1 AND (?3 IS NULL OR topic = ?3) ORDER BY seq LIMIT ?2",
    )?;
    let rows = statement.query_map(params![seen, limit, topic], |row| {
        let data: String = row.get(5)?;
        let event = Event {
            seq: row.get(0)?,
            at_ms: row.get(1)?,
            topic: row.get(2)?,
            kind: row.get(3)?,
            actor: row.get(4)?,
            data: Value::Null,
        };
        Ok((event, data))
    })?;
    let mut events = Vec::new();
    for row in rows {
        let (event, data) = row?;
        events.push(Event { data: serde_json::from_str(&data)?, ..event });
    }
    Ok(Replay::Events(events))
}

pub(crate) fn prune(connection: &Connection, before_ms: i64) -> Result<usize> {
    // Only a run of the oldest events may go, so that what is left has no hole in it.
    let removed = connection.execute(
        "DELETE FROM events WHERE seq < coalesce(
            (SELECT min(seq) FROM events WHERE at_ms >= ?1), (SELECT max(seq) + 1 FROM events))",
        [before_ms],
    )?;
    Ok(removed)
}

/// Deletes everything that the log says about one thing, such as a chat that the user deleted.
///
/// Clients that missed these events never get them, so say afterwards that it is gone.
pub fn forget_events(tx: &mut Tx<'_>, topic: &str) -> Result<()> {
    tx.connection().execute("DELETE FROM events WHERE topic = ?1", [topic])?;
    Ok(())
}

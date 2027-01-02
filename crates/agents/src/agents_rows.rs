//! From rows of the database to the types of this feature.

use std::str::FromStr;

use huxflux_kernel::AgentId;
use huxflux_protocol::{Author, Failure};
use rusqlite::{Row, types::Type};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
    agents_entries::Entry,
    agents_model::{AgentRecord, Message, MessageState, Question, Turn},
    agents_naming::NameSource,
    agents_turn::TurnState,
};

pub(crate) fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

pub(crate) fn optional_id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<Option<T>> {
    row.get::<_, Option<String>>(column)?.map(|text| text.parse()).transpose().map_err(broken)
}

pub(crate) fn id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    row.get::<_, String>(column)?.parse().map_err(broken)
}

pub(crate) fn json(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<Value>> {
    parsed(row, column)
}

pub(crate) fn parsed<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(column)?;
    text.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)
}

pub(crate) fn id_row(row: &Row<'_>) -> rusqlite::Result<AgentId> {
    id(row, "id")
}

pub(crate) fn agent_row(row: &Row<'_>) -> rusqlite::Result<AgentRecord> {
    Ok(AgentRecord {
        id: id(row, "id")?,
        name: row.get("name")?,
        name_source: state_of(row, "name_source", &NameSource::ALL, NameSource::as_str)?,
        harness: row.get("harness")?,
        account: id(row, "account")?,
        machine: id(row, "machine")?,
        workspace: id(row, "workspace")?,
        started_by: optional_id(row, "started_by")?,
        connection: optional_id(row, "connection")?,
        chosen_because: row.get("chosen_because")?,
        settings: serde_json::from_str(&row.get::<_, String>("settings")?).map_err(broken)?,
    })
}

pub(crate) fn state_of<T: Copy>(
    row: &Row<'_>,
    column: &str,
    all: &[T],
    name: fn(T) -> &'static str,
) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    all.iter()
        .copied()
        .find(|state| name(*state) == text)
        .ok_or_else(|| broken(std::io::Error::other(format!("unknown {column} {text}"))))
}

pub(crate) fn turn_row(row: &Row<'_>) -> rusqlite::Result<Turn> {
    let (code, message): (Option<String>, Option<String>) =
        (row.get("failure_code")?, row.get("failure_message")?);
    Ok(Turn {
        id: id(row, "id")?,
        agent: id(row, "agent")?,
        message: id(row, "message")?,
        state: state_of(row, "state", &TurnState::ALL, TurnState::as_str)?,
        confirmed: row.get("confirmed")?,
        harness: row.get("harness")?,
        account: id(row, "account")?,
        handover: row.get("handover")?,
        dismissed: row.get("dismissed")?,
        started_at_ms: row.get("started_at_ms")?,
        ended_at_ms: row.get("ended_at_ms")?,
        failure: code.zip(message).map(|(code, message)| Failure { code, message }),
    })
}

pub(crate) fn message_row(row: &Row<'_>) -> rusqlite::Result<Message> {
    Ok(Message {
        id: id(row, "id")?,
        agent: id(row, "agent")?,
        author: parsed(row, "sender")?.unwrap_or(Author::Huxflux {}),
        tags: parsed(row, "tags")?.unwrap_or_default(),
        held: row.get("held")?,
        approval: optional_id(row, "approval")?,
        about: row.get("about")?,
        text: row.get("text")?,
        reply_to: parsed(row, "reply_to")?,
        command: row.get("is_command")?,
        files: parsed(row, "files")?.unwrap_or_default(),
        state: state_of(row, "state", &MessageState::ALL, MessageState::as_str)?,
        sent_at_ms: row.get("sent_at_ms")?,
        turn: optional_id(row, "turn")?,
    })
}

pub(crate) fn question_row(row: &Row<'_>) -> rusqlite::Result<Question> {
    Ok(Question {
        id: id(row, "id")?,
        turn: id(row, "turn")?,
        content: json(row, "content")?.unwrap_or_default(),
        answer: json(row, "answer")?,
    })
}

pub(crate) fn entry_row(row: &Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        position: row.get("position")?,
        seq: row.get("seq")?,
        id: id(row, "id")?,
        turn: id(row, "turn")?,
        at_ms: row.get("at_ms")?,
        ended_at_ms: row.get("ended_at_ms")?,
        kind: row.get("kind")?,
        reactions: parsed(row, "reactions")?.unwrap_or_default(),
        pinned_at_ms: row.get("pinned_at_ms")?,
        content: json(row, "content")?.unwrap_or_default(),
    })
}

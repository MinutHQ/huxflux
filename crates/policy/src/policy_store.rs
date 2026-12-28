//! The only file with SQL.

use std::{fmt::Display, str::FromStr};

use huxflux_kernel::{AgentId, EntryId, GrantId, RequestId, Result};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::{
    policy_levels::{Action, Level, Scope},
    policy_model::{Grant, Request, RequestState, Subject, Terms},
};

fn scope_key(scope: Scope) -> String {
    match scope {
        Scope::Default => "default".into(),
        Scope::Project(project) => project.to_string(),
        Scope::Agent(agent) => agent.to_string(),
    }
}

fn parsed<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    text.parse().map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))
}

/// Reads one of the enums that have a fixed text.
fn named<T: Copy>(
    row: &Row<'_>,
    column: &str,
    all: &[T],
    name: fn(T) -> &'static str,
) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    all.iter().copied().find(|value| name(*value) == text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(0, Type::Text, format!("unknown {column}: {text}").into())
    })
}

fn project(row: &Row<'_>) -> rusqlite::Result<Option<huxflux_kernel::ProjectId>> {
    match row.get_ref("project")? {
        rusqlite::types::ValueRef::Null => Ok(None),
        _ => parsed(row, "project").map(Some),
    }
}

fn text(value: Option<impl Display>) -> Option<String> {
    value.map(|value| value.to_string())
}

pub(crate) fn level(connection: &Connection, scope: Scope, action: Action) -> Result<Option<Level>> {
    let level = connection
        .prepare_cached("SELECT level FROM policy_levels WHERE scope = ?1 AND action = ?2")?
        .query_row(params![scope_key(scope), action.as_str()], |row| {
            named(row, "level", Level::ALL, Level::as_str)
        })
        .optional()?;
    Ok(level)
}

/// Without a level, the scope no longer decides about this action.
pub(crate) fn save_level(
    connection: &Connection,
    scope: Scope,
    action: Action,
    level: Option<Level>,
) -> Result<()> {
    let scope = scope_key(scope);
    if let Some(level) = level {
        connection.execute(
            "INSERT INTO policy_levels (scope, action, level) VALUES (?1, ?2, ?3)
             ON CONFLICT DO UPDATE SET level = excluded.level",
            params![scope, action.as_str(), level.as_str()],
        )?;
    } else {
        connection.execute(
            "DELETE FROM policy_levels WHERE scope = ?1 AND action = ?2",
            params![scope, action.as_str()],
        )?;
    }
    Ok(())
}

fn read_grant(row: &Row<'_>) -> rusqlite::Result<Grant> {
    let gates: String = row.get("gates")?;
    let gates = serde_json::from_str(&gates)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))?;
    Ok(Grant {
        id: parsed(row, "id")?,
        agent: parsed(row, "agent")?,
        project: project(row)?,
        action: named(row, "action", Action::ALL, Action::as_str)?,
        message: parsed(row, "message")?,
        terms: Terms { gates, once: row.get("once")?, expires_at_ms: row.get("expires_at_ms")? },
        created_at_ms: row.get("created_at_ms")?,
        ended_at_ms: row.get("ended_at_ms")?,
    })
}

pub(crate) fn insert_grant(connection: &Connection, grant: &Grant) -> Result<()> {
    connection.execute(
        "INSERT INTO policy_grants
             (id, agent, project, action, message, gates, once, expires_at_ms, created_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            grant.id.to_string(),
            grant.agent.to_string(),
            text(grant.project),
            grant.action.as_str(),
            grant.message.to_string(),
            serde_json::to_string(&grant.terms.gates)?,
            grant.terms.once,
            grant.terms.expires_at_ms,
            grant.created_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn grant(connection: &Connection, id: GrantId) -> Result<Option<Grant>> {
    let grant = connection
        .prepare_cached("SELECT * FROM policy_grants WHERE id = ?1")?
        .query_row([id.to_string()], read_grant)
        .optional()?;
    Ok(grant)
}

pub(crate) fn grant_from_message(
    connection: &Connection,
    agent: AgentId,
    action: Action,
    message: EntryId,
) -> Result<Option<Grant>> {
    let grant = connection
        .prepare_cached("SELECT * FROM policy_grants WHERE agent = ?1 AND action = ?2 AND message = ?3")?
        .query_row(params![agent.to_string(), action.as_str(), message.to_string()], read_grant)
        .optional()?;
    Ok(grant)
}

/// Grants that were not used up or taken back. Some may have expired.
pub(crate) fn open_grants(connection: &Connection, action: Option<Action>) -> Result<Vec<Grant>> {
    let mut statement = connection.prepare_cached(
        "SELECT * FROM policy_grants
         WHERE ended_at_ms IS NULL AND action = coalesce(?1, action) ORDER BY id",
    )?;
    let rows = statement.query_map([action.map(Action::as_str)], read_grant)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    Used,
    TakenBack,
}

pub(crate) fn end_grant(connection: &Connection, id: GrantId, end: End, now: Timestamp) -> Result<()> {
    connection.execute(
        "UPDATE policy_grants SET ended_at_ms = ?2, taken_back = ?3 WHERE id = ?1 AND ended_at_ms IS NULL",
        params![id.to_string(), now.as_millisecond(), end == End::TakenBack],
    )?;
    Ok(())
}

/// When a grant for this action was last taken back from this agent. Using one up doesn't count.
pub(crate) fn last_taken_back(
    connection: &Connection,
    agent: AgentId,
    action: Action,
) -> Result<Option<Timestamp>> {
    let ended: Option<i64> = connection
        .prepare_cached(
            "SELECT max(ended_at_ms) FROM policy_grants WHERE agent = ?1 AND action = ?2 AND taken_back",
        )?
        .query_row(params![agent.to_string(), action.as_str()], |row| row.get(0))?;
    Ok(ended.map(Timestamp::from_millisecond).transpose()?)
}

fn read_request(row: &Row<'_>) -> rusqlite::Result<Request> {
    Ok(Request {
        id: parsed(row, "id")?,
        agent: parsed(row, "agent")?,
        project: project(row)?,
        action: named(row, "action", Action::ALL, Action::as_str)?,
        target: row.get("target")?,
        summary: row.get("summary")?,
        state: named(row, "state", RequestState::ALL, RequestState::as_str)?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

pub(crate) fn insert_request(connection: &Connection, request: &Request) -> Result<()> {
    connection.execute(
        "INSERT INTO policy_requests (id, agent, project, action, target, summary, state, created_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            request.id.to_string(),
            request.agent.to_string(),
            text(request.project),
            request.action.as_str(),
            request.target,
            request.summary,
            request.state.as_str(),
            request.created_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn request(connection: &Connection, id: RequestId) -> Result<Option<Request>> {
    let request = connection
        .prepare_cached("SELECT * FROM policy_requests WHERE id = ?1")?
        .query_row([id.to_string()], read_request)
        .optional()?;
    Ok(request)
}

/// The question about exactly this, unless it is closed.
pub(crate) fn open_request(
    connection: &Connection,
    subject: Subject,
    action: Action,
    target: &str,
) -> Result<Option<Request>> {
    let request = connection
        .prepare_cached(
            "SELECT * FROM policy_requests
             WHERE agent = ?1 AND action = ?2 AND target = ?3 AND state <> 'closed'",
        )?
        .query_row(params![subject.agent.to_string(), action.as_str(), target], read_request)
        .optional()?;
    Ok(request)
}

pub(crate) fn waiting_requests(connection: &Connection) -> Result<Vec<Request>> {
    let mut statement =
        connection.prepare_cached("SELECT * FROM policy_requests WHERE state = 'waiting' ORDER BY id")?;
    let rows = statement.query_map([], read_request)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn save_request_state(connection: &Connection, id: RequestId, state: RequestState) -> Result<()> {
    connection.execute(
        "UPDATE policy_requests SET state = ?2 WHERE id = ?1",
        params![id.to_string(), state.as_str()],
    )?;
    Ok(())
}

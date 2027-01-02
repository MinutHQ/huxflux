use huxflux_kernel::{AgentId, ConnectionId, OutsideRequestId, ProjectId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::connections_model::{Request, State};

pub(crate) fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

/// For the names of states and kinds, which are the same in JSON.
fn word<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<T> {
    serde_json::from_value(Value::String(row.get(column)?)).map_err(broken)
}

fn written(word: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_value(word)?.as_str().unwrap_or_default().to_owned())
}

pub(crate) fn id<T: std::str::FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    row.get::<_, String>(column)?.parse().map_err(broken)
}

pub(crate) fn maybe_id<T: std::str::FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<Option<T>> {
    row.get::<_, Option<String>>(column)?.map(|text| text.parse().map_err(broken)).transpose()
}

fn request(row: &Row<'_>) -> rusqlite::Result<Request> {
    Ok(Request {
        id: id(row, "id")?,
        connection: id(row, "connection")?,
        kind: word(row, "kind")?,
        title: row.get("title")?,
        agent: id(row, "agent")?,
        message: maybe_id(row, "message")?,
        task: maybe_id(row, "task")?,
        project: maybe_id(row, "project")?,
        state: word(row, "state")?,
        told: serde_json::from_str(&row.get::<_, String>("told")?).map_err(broken)?,
        created_at_ms: row.get("created_at_ms")?,
        changed_at_ms: row.get("changed_at_ms")?,
    })
}

pub(crate) fn save(connection: &Connection, one: &Request) -> Result<()> {
    connection.execute(
        "INSERT INTO connections_requests
         (id, connection, kind, title, agent, message, task, project, state, told, created_at_ms, changed_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT (id) DO UPDATE SET message = ?6, state = ?9, told = ?10, changed_at_ms = ?12",
        params![
            one.id.to_string(),
            one.connection.to_string(),
            written(&one.kind)?,
            one.title,
            one.agent.to_string(),
            one.message.map(|id| id.to_string()),
            one.task.map(|id| id.to_string()),
            one.project.map(|id| id.to_string()),
            written(&one.state)?,
            serde_json::to_string(&one.told)?,
            one.created_at_ms,
            one.changed_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn find(
    connection: &Connection,
    owner: ConnectionId,
    id: OutsideRequestId,
) -> Result<Option<Request>> {
    let sql = "SELECT * FROM connections_requests WHERE id = ?1 AND connection = ?2";
    let ids = [id.to_string(), owner.to_string()];
    Ok(connection.prepare_cached(sql)?.query_row(ids, request).optional()?)
}

/// Of every connection, or of one. Oldest first.
pub(crate) fn open(connection: &Connection, owner: Option<ConnectionId>) -> Result<Vec<Request>> {
    let sql = "SELECT * FROM connections_requests WHERE state IN ('working', 'input_required')
               AND (?1 IS NULL OR connection = ?1) ORDER BY id";
    let owner = owner.map(|id| id.to_string());
    Ok(connection.prepare_cached(sql)?.query_map([owner], request)?.collect::<rusqlite::Result<_>>()?)
}

/// What a list shows, the newest change first.
#[derive(Clone, Debug, Default)]
pub(crate) struct Page {
    pub(crate) agent: Option<String>,
    /// And whether it needs the user.
    pub(crate) state: Option<(State, bool)>,
    pub(crate) since_ms: Option<i64>,
    /// The last one of the page before.
    pub(crate) after: Option<(i64, OutsideRequestId)>,
    pub(crate) limit: usize,
}

const MATCHES: &str = "connection = ?1 AND (?2 IS NULL OR agent = ?2) AND (?3 IS NULL OR state = ?3)
                       AND (?4 IS NULL OR changed_at_ms >= ?4)
                       AND (?5 IS NULL OR json_extract(told, '$.needs_user') = ?5)";

pub(crate) fn page(connection: &Connection, owner: ConnectionId, page: &Page) -> Result<Vec<Request>> {
    let sql = format!(
        "SELECT * FROM connections_requests WHERE {MATCHES}
         AND (?6 IS NULL OR (changed_at_ms, id) < (?6, ?7)) ORDER BY changed_at_ms DESC, id DESC LIMIT ?8"
    );
    let (state, needs_user) = page.state.unzip();
    let state = state.map(|state| written(&state)).transpose()?;
    let (at_ms, id) = page.after.map(|(at_ms, id)| (at_ms, id.to_string())).unzip();
    let limit = i64::try_from(page.limit).unwrap_or(i64::MAX);
    let values = params![owner.to_string(), page.agent, state, page.since_ms, needs_user, at_ms, id, limit];
    Ok(connection.prepare_cached(&sql)?.query_map(values, request)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn count(connection: &Connection, owner: ConnectionId, page: &Page) -> Result<i64> {
    let sql = format!("SELECT count(*) FROM connections_requests WHERE {MATCHES}");
    let (state, needs_user) = page.state.unzip();
    let state = state.map(|state| written(&state)).transpose()?;
    let values = params![owner.to_string(), page.agent, state, page.since_ms, needs_user];
    Ok(connection.prepare_cached(&sql)?.query_row(values, |row| row.get(0))?)
}

/// Whether this agent has worked on a request of this connection.
pub(crate) fn knows(connection: &Connection, owner: ConnectionId, agent: &str) -> Result<bool> {
    let sql = "SELECT 1 FROM connections_requests WHERE connection = ?1 AND agent = ?2";
    Ok(connection.prepare_cached(sql)?.exists([&owner.to_string(), agent])?)
}

/// The newest request that this agent works for, itself or in a project.
pub(crate) fn newest_for(
    connection: &Connection,
    owner: ConnectionId,
    agent: AgentId,
    project: Option<ProjectId>,
) -> Result<Option<OutsideRequestId>> {
    let sql = "SELECT id FROM connections_requests WHERE connection = ?1 AND (agent = ?2 OR project = ?3)
               ORDER BY id DESC LIMIT 1";
    let ids = params![owner.to_string(), agent.to_string(), project.map(|id| id.to_string())];
    Ok(connection.prepare_cached(sql)?.query_row(ids, |row| id(row, "id")).optional()?)
}

/// The newest one that hasn't ended.
pub(crate) fn newest_open(
    connection: &Connection,
    owner: ConnectionId,
    agent: AgentId,
) -> Result<Option<OutsideRequestId>> {
    let sql = "SELECT id FROM connections_requests WHERE connection = ?1 AND agent = ?2
               AND state IN ('working', 'input_required') ORDER BY id DESC LIMIT 1";
    let ids = [owner.to_string(), agent.to_string()];
    Ok(connection.prepare_cached(sql)?.query_row(ids, |row| id(row, "id")).optional()?)
}

/// What this agent was asked for, the newest first.
pub(crate) fn newest_of(
    connection: &Connection,
    owner: ConnectionId,
    agent: AgentId,
) -> Result<Vec<Request>> {
    let sql =
        "SELECT * FROM connections_requests WHERE connection = ?1 AND agent = ?2 ORDER BY id DESC LIMIT 20";
    let ids = [owner.to_string(), agent.to_string()];
    Ok(connection.prepare_cached(sql)?.query_map(ids, request)?.collect::<rusqlite::Result<_>>()?)
}

/// The fingerprint of what was sent with this key, and the request that it belongs to.
pub(crate) fn with_key(
    connection: &Connection,
    owner: ConnectionId,
    key: &str,
) -> Result<Option<(String, OutsideRequestId)>> {
    let sql = "SELECT fingerprint, request FROM connections_keys WHERE connection = ?1 AND key = ?2";
    let read = |row: &Row<'_>| Ok((row.get("fingerprint")?, id(row, "request")?));
    Ok(connection.prepare_cached(sql)?.query_row([&owner.to_string(), key], read).optional()?)
}

pub(crate) fn save_key(
    connection: &Connection,
    owner: ConnectionId,
    key: &str,
    fingerprint: &str,
    request: OutsideRequestId,
) -> Result<()> {
    connection.execute(
        "INSERT INTO connections_keys (connection, key, fingerprint, request) VALUES (?1, ?2, ?3, ?4)",
        params![owner.to_string(), key, fingerprint, request.to_string()],
    )?;
    Ok(())
}

pub(crate) fn seen(connection: &Connection) -> Result<Option<u64>> {
    let read = connection.prepare_cached("SELECT seq FROM connections_seen")?.query_row([], |row| row.get(0));
    Ok(read.optional()?)
}

pub(crate) fn save_seen(connection: &Connection, seq: u64) -> Result<()> {
    let sql = "INSERT INTO connections_seen (id, seq) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET seq = ?1";
    connection.prepare_cached(sql)?.execute([seq])?;
    Ok(())
}

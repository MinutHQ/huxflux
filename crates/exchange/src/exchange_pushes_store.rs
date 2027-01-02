use huxflux_kernel::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{exchange_pushes_model::Push, exchange_store::broken};

fn push_row(row: &Row<'_>) -> rusqlite::Result<Push> {
    let agent: Option<String> = row.get("agent")?;
    Ok(Push {
        key: row.get("key")?,
        artifact: row.get::<_, String>("artifact")?.parse().map_err(broken)?,
        server: row.get::<_, String>("server")?.parse().map_err(broken)?,
        space: row.get("space")?,
        version: row.get("version")?,
        agent: agent.map(|agent| agent.parse().map_err(broken)).transpose()?,
        failures: row.get("failures")?,
    })
}

pub(crate) fn add(connection: &Connection, new: &Push, due_at_ms: Option<i64>) -> Result<()> {
    let sql = "INSERT INTO exchange_pushes (key, artifact, server, space, version, agent, due_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
    let Push { key, artifact, server, space, version, agent, .. } = new;
    let (artifact, server) = (artifact.to_string(), server.to_string());
    let agent = agent.map(|agent| agent.to_string());
    connection.execute(sql, params![key, artifact, server, space, version, agent, due_at_ms])?;
    Ok(())
}

/// The same one that is still on its way. A new artifact may be there already, so an earlier version of it counts
/// too.
pub(crate) fn same(connection: &Connection, new: &Push) -> Result<Option<Push>> {
    let sql = "SELECT * FROM exchange_pushes WHERE artifact = ?1 AND server = ?2 AND space IS ?3
               AND (version = ?4 OR space IS NOT NULL) AND agent IS ?5";
    let Push { artifact, server, space, version, agent, .. } = new;
    let agent = agent.map(|agent| agent.to_string());
    let values = params![artifact.to_string(), server.to_string(), space, version, agent];
    Ok(connection.query_row(sql, values, push_row).optional()?)
}

/// `None` if the user disconnected the server, or it is done already.
pub(crate) fn push(connection: &Connection, key: &str) -> Result<Option<Push>> {
    let sql = "SELECT * FROM exchange_pushes WHERE key = ?1";
    Ok(connection.query_row(sql, [key], push_row).optional()?)
}

pub(crate) fn due(connection: &Connection, now_ms: i64) -> Result<Vec<Push>> {
    let sql = "SELECT * FROM exchange_pushes WHERE due_at_ms <= ?1 ORDER BY due_at_ms LIMIT 8";
    let mut query = connection.prepare_cached(sql)?;
    Ok(query.query_map([now_ms], push_row)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn next_due(connection: &Connection) -> Result<Option<i64>> {
    let sql = "SELECT min(due_at_ms) FROM exchange_pushes";
    Ok(connection.query_row(sql, [], |row| row.get(0))?)
}

pub(crate) fn plan(connection: &Connection, key: &str, failures: u32, due_at_ms: i64) -> Result<()> {
    let sql = "UPDATE exchange_pushes SET failures = ?2, due_at_ms = ?3 WHERE key = ?1";
    connection.execute(sql, params![key, failures, due_at_ms])?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, key: &str) -> Result<()> {
    connection.execute("DELETE FROM exchange_pushes WHERE key = ?1", [key])?;
    Ok(())
}

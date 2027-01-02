use huxflux_kernel::{AgentId, EntryId, Result};
use rusqlite::{Connection, params};

use crate::agents_store::one;

pub(crate) fn is_pinned(connection: &Connection, entry: EntryId) -> Result<bool> {
    let sql = "SELECT 1 FROM agents_pins WHERE entry = ?1";
    Ok(one(connection, sql, [entry.to_string()], |_| Ok(()))?.is_some())
}

pub(crate) fn count(connection: &Connection, agent: AgentId) -> Result<usize> {
    let sql = "SELECT count(*) AS count FROM agents_pins WHERE agent = ?1";
    Ok(one(connection, sql, [agent.to_string()], |row| row.get("count"))?.unwrap_or_default())
}

pub(crate) fn add(connection: &Connection, agent: AgentId, entry: EntryId, at_ms: i64) -> Result<()> {
    let sql = "INSERT INTO agents_pins (entry, agent, at_ms) VALUES (?1, ?2, ?3)";
    connection.execute(sql, params![entry.to_string(), agent.to_string(), at_ms])?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, entry: EntryId) -> Result<()> {
    connection.execute("DELETE FROM agents_pins WHERE entry = ?1", [entry.to_string()])?;
    Ok(())
}

use huxflux_kernel::{AgentId, Result};
use rusqlite::{Connection, params};

use crate::{agents_archiving::Archiving, agents_rows::parsed, agents_store::one};

pub(crate) fn saved_archiving(connection: &Connection) -> Result<Archiving> {
    let sql = "SELECT settings FROM agents_archiving";
    Ok(one(connection, sql, [], |row| parsed(row, "settings"))?.flatten().unwrap_or_default())
}

pub(crate) fn save_archiving(connection: &Connection, settings: Archiving) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO agents_archiving (id, settings) VALUES (1, ?1)";
    connection.execute(sql, [serde_json::to_string(&settings)?])?;
    Ok(())
}

pub(crate) fn is_merged(connection: &Connection, agent: AgentId) -> Result<bool> {
    let sql = "SELECT is_merged FROM agents WHERE id = ?1";
    Ok(one(connection, sql, [agent.to_string()], |row| row.get("is_merged"))?.unwrap_or_default())
}

pub(crate) fn save_merged(connection: &Connection, agent: AgentId, is_merged: bool) -> Result<()> {
    let sql = "UPDATE agents SET is_merged = ?2 WHERE id = ?1";
    connection.execute(sql, params![agent.to_string(), is_merged])?;
    Ok(())
}

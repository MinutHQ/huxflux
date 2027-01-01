use huxflux_kernel::{AgentId, ConnectionId, Result};
use rusqlite::{Connection, Row};

use crate::access_connections_store::broken;

pub(crate) fn mute(connection: &Connection, id: ConnectionId, agent: Option<AgentId>) -> Result<()> {
    let sql = "INSERT INTO access_mutes (connection, agent) VALUES (?1, ?2) ON CONFLICT DO NOTHING";
    connection.execute(sql, [id.to_string(), place(agent)])?;
    Ok(())
}

pub(crate) fn unmute(connection: &Connection, id: ConnectionId, agent: Option<AgentId>) -> Result<()> {
    let sql = "DELETE FROM access_mutes WHERE connection = ?1 AND agent = ?2";
    connection.execute(sql, [id.to_string(), place(agent)])?;
    Ok(())
}

fn place(agent: Option<AgentId>) -> String {
    agent.map(|agent| agent.to_string()).unwrap_or_default()
}

/// The chats where it is muted. `None` is for all.
pub(crate) fn mutes(connection: &Connection, id: ConnectionId) -> Result<Vec<Option<AgentId>>> {
    let sql = "SELECT agent FROM access_mutes WHERE connection = ?1 ORDER BY agent";
    let row = |row: &Row<'_>| {
        let agent: String = row.get(0)?;
        if agent.is_empty() { Ok(None) } else { agent.parse().map(Some).map_err(broken) }
    };
    Ok(connection.prepare_cached(sql)?.query_map([id.to_string()], row)?.collect::<rusqlite::Result<_>>()?)
}

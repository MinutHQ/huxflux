use huxflux_kernel::{AgentId, Result};
use rusqlite::{Connection, Row, params};

use crate::{
    agents_rows::id,
    agents_store::{many, one},
    agents_usage::{Interrupted, UsageLimit},
};

const LIMIT: &str = "SELECT l.*, t.harness FROM agents_usage_limits l JOIN agents_turns t ON t.id = l.turn";

fn row(row: &Row<'_>) -> rusqlite::Result<Interrupted> {
    let limit = UsageLimit {
        turn: id(row, "turn")?,
        harness: row.get("harness")?,
        resets_at_ms: row.get("resets_at_ms")?,
        waiting: row.get("waiting")?,
    };
    Ok(Interrupted { agent: id(row, "agent")?, limit })
}

pub(crate) fn limit(connection: &Connection, agent: AgentId) -> Result<Option<UsageLimit>> {
    let found = one(connection, &format!("{LIMIT} WHERE l.agent = ?1"), [agent.to_string()], row)?;
    Ok(found.map(|found| found.limit))
}

pub(crate) fn waiting(connection: &Connection) -> Result<Vec<Interrupted>> {
    many(connection, &format!("{LIMIT} WHERE l.waiting ORDER BY l.resets_at_ms, l.agent"), [], row)
}

pub(crate) fn save(connection: &Connection, agent: AgentId, limit: &UsageLimit) -> Result<()> {
    connection.execute(
        "INSERT OR REPLACE INTO agents_usage_limits (agent, turn, resets_at_ms, waiting) VALUES (?1, ?2, ?3, ?4)",
        params![agent.to_string(), limit.turn.to_string(), limit.resets_at_ms, limit.waiting],
    )?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, agent: AgentId) -> Result<()> {
    connection.execute("DELETE FROM agents_usage_limits WHERE agent = ?1", [agent.to_string()])?;
    Ok(())
}

use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, MachineId, Result};
use rusqlite::{Connection, Row, params};

use crate::{
    agents_rows::id,
    agents_seat::Seat,
    agents_store::{many, one},
    agents_usage::{Interrupted, UsageLimit},
};

const LIMIT: &str =
    "SELECT l.*, t.harness, t.account FROM agents_usage_limits l JOIN agents_turns t ON t.id = l.turn";

fn row(row: &Row<'_>) -> rusqlite::Result<Interrupted> {
    let limit = UsageLimit {
        turn: id(row, "turn")?,
        harness: row.get("harness")?,
        account: id(row, "account")?,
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

/// The accounts whose usage limit holds up an agent on this machine now, and until when if that is known.
pub(crate) fn reached(
    connection: &Connection,
    machine: MachineId,
    now_ms: i64,
) -> Result<BTreeMap<Seat, Option<i64>>> {
    let sql = format!(
        "{LIMIT} JOIN agents a ON a.id = l.agent
         WHERE a.machine = ?1 AND (l.resets_at_ms IS NULL OR l.resets_at_ms > ?2) ORDER BY l.resets_at_ms"
    );
    let found = many(connection, &sql, params![machine.to_string(), now_ms], row)?;
    Ok(found.into_iter().map(|held| (held.limit.seat(), held.limit.resets_at_ms)).collect())
}

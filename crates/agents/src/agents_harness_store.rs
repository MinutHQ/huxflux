//! What each harness knows of an agent's conversation, and how it is set.

use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, MachineId, Result};
use rusqlite::{Connection, Row, params};
use serde_json::Value;

use crate::{
    agents_offered::Changes,
    agents_rows::{id, json, parsed},
    agents_seat::Seat,
    agents_sessions::HarnessSession,
    agents_store::{many, one},
    agents_versions::Sessions,
};

/// Does nothing if the agent has used it before.
pub(crate) fn add(connection: &Connection, agent: AgentId, harness: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_harnesses (agent, harness) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        [&agent.to_string(), harness],
    )?;
    Ok(())
}

pub(crate) fn switch(connection: &Connection, agent: AgentId, seat: &Seat) -> Result<()> {
    add(connection, agent, &seat.harness)?;
    let sql = "UPDATE agents SET harness = ?2, account = ?3 WHERE id = ?1";
    connection.execute(sql, [&agent.to_string(), &seat.harness, &seat.account.to_string()])?;
    Ok(())
}

fn session_row(row: &Row<'_>) -> rusqlite::Result<HarnessSession> {
    Ok(HarnessSession {
        session: row.get("session")?,
        fork_at: row.get("fork_at")?,
        seen: row.get("seen")?,
        tokens: row.get("tokens")?,
        size: row.get("size")?,
    })
}

/// Of every account that the agent has used.
pub(crate) fn sessions(connection: &Connection, agent: AgentId) -> Result<Sessions> {
    let sql = "SELECT * FROM agents_sessions WHERE agent = ?1";
    let row = |row: &Row<'_>| {
        let seat = Seat { harness: row.get("harness")?, account: id(row, "account")? };
        Ok((seat, session_row(row)?))
    };
    Ok(many(connection, sql, [agent.to_string()], row)?.into_iter().collect())
}

/// Empty if the agent hasn't used this harness with this account.
pub(crate) fn session(connection: &Connection, agent: AgentId, seat: &Seat) -> Result<HarnessSession> {
    let sql = "SELECT * FROM agents_sessions WHERE agent = ?1 AND harness = ?2 AND account = ?3";
    let which = [&agent.to_string(), &seat.harness, &seat.account.to_string()];
    Ok(one(connection, sql, which, session_row)?.unwrap_or_default())
}

pub(crate) fn agent_with(connection: &Connection, harness: &str, session: &str) -> Result<Option<AgentId>> {
    let sql = "SELECT s.agent FROM agents_sessions s JOIN agents a ON a.id = s.agent
               WHERE s.harness = ?1 AND s.session = ?2 AND a.deleted_at_ms IS NULL ORDER BY s.agent LIMIT 1";
    one(connection, sql, [harness, session], |row| id(row, "agent"))
}

pub(crate) fn save_session(
    connection: &Connection,
    agent: AgentId,
    seat: &Seat,
    now: &HarnessSession,
) -> Result<()> {
    connection.execute(
        "INSERT OR REPLACE INTO agents_sessions (agent, harness, account, session, fork_at, seen, tokens, size)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            agent.to_string(),
            seat.harness,
            seat.account.to_string(),
            now.session,
            now.fork_at,
            now.seen,
            now.tokens,
            now.size,
        ],
    )?;
    Ok(())
}

pub(crate) fn save_settings(
    connection: &Connection,
    agent: AgentId,
    harness: &str,
    settings: &BTreeMap<String, Value>,
) -> Result<()> {
    connection.execute(
        "UPDATE agents_harnesses SET settings = ?3 WHERE agent = ?1 AND harness = ?2",
        [&agent.to_string(), harness, &serde_json::to_string(settings)?],
    )?;
    Ok(())
}

/// False if this was known, or the agent is not on this machine.
pub(crate) fn save_offered(
    connection: &Connection,
    machine: MachineId,
    agent: AgentId,
    harness: &str,
    offered: &Value,
) -> Result<bool> {
    let changed = connection.execute(
        "UPDATE agents_harnesses SET offered_settings = ?4, unreported = NULL
         WHERE agent = ?1 AND harness = ?3 AND (offered_settings IS NOT ?4 OR unreported IS NOT NULL)
         AND agent IN (SELECT id FROM agents WHERE machine = ?2)",
        [&agent.to_string(), &machine.to_string(), harness, &offered.to_string()],
    )?;
    Ok(changed > 0)
}

/// What the agent can be set to with this harness. Known once its program has started for the first time.
pub(crate) fn offered(connection: &Connection, agent: AgentId, harness: &str) -> Result<Option<Value>> {
    let sql = "SELECT offered_settings FROM agents_harnesses WHERE agent = ?1 AND harness = ?2";
    let row = |row: &Row<'_>| json(row, "offered_settings");
    Ok(one(connection, sql, [&agent.to_string(), harness], row)?.flatten())
}

/// What the user changed since the harness last said how it is set.
pub(crate) fn unreported(connection: &Connection, agent: AgentId, harness: &str) -> Result<Changes> {
    let sql = "SELECT unreported FROM agents_harnesses WHERE agent = ?1 AND harness = ?2";
    let row = |row: &Row<'_>| parsed(row, "unreported");
    Ok(one(connection, sql, [&agent.to_string(), harness], row)?.flatten().unwrap_or_default())
}

pub(crate) fn save_unreported(
    connection: &Connection,
    agent: AgentId,
    harness: &str,
    changes: &Changes,
) -> Result<()> {
    let sql = "UPDATE agents_harnesses SET unreported = ?3 WHERE agent = ?1 AND harness = ?2";
    connection.execute(sql, [&agent.to_string(), harness, &serde_json::to_string(changes)?])?;
    Ok(())
}

/// From any machine if nobody has used it on this one, which is `false`.
pub(crate) fn offered_anywhere(
    connection: &Connection,
    machine: MachineId,
    harness: &str,
) -> Result<Option<(Value, bool)>> {
    let sql = "SELECT h.offered_settings, a.machine = ?1 AS is_here
               FROM agents_harnesses h JOIN agents a ON a.id = h.agent
               WHERE h.harness = ?2 AND h.offered_settings IS NOT NULL
               ORDER BY is_here DESC, a.id DESC LIMIT 1";
    let row = |row: &Row<'_>| Ok((json(row, "offered_settings")?, row.get("is_here")?));
    let found: Option<(Option<Value>, bool)> = one(connection, sql, [&machine.to_string(), harness], row)?;
    Ok(found.and_then(|(offered, is_here)| Some((offered?, is_here))))
}

/// The same from the newest agent that used this harness on this machine.
pub(crate) fn offered_to_others(
    connection: &Connection,
    machine: MachineId,
    harness: &str,
) -> Result<Option<Value>> {
    let sql = "SELECT h.offered_settings FROM agents_harnesses h JOIN agents a ON a.id = h.agent
               WHERE a.machine = ?1 AND h.harness = ?2 AND h.offered_settings IS NOT NULL
               ORDER BY a.id DESC LIMIT 1";
    let row = |row: &Row<'_>| json(row, "offered_settings");
    Ok(one(connection, sql, [&machine.to_string(), harness], row)?.flatten())
}

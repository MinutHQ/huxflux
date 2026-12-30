//! What each harness knows of an agent's conversation, and how it is set.

use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, MachineId, Result};
use rusqlite::{Connection, Row, params};
use serde_json::Value;

use crate::{agents_rows::json, agents_sessions::HarnessSession, agents_store::one};

/// Does nothing if the agent has used it before.
pub(crate) fn add(connection: &Connection, agent: AgentId, harness: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_harnesses (agent, harness) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        [&agent.to_string(), harness],
    )?;
    Ok(())
}

pub(crate) fn switch(connection: &Connection, agent: AgentId, harness: &str) -> Result<()> {
    add(connection, agent, harness)?;
    connection.execute("UPDATE agents SET harness = ?2 WHERE id = ?1", [&agent.to_string(), harness])?;
    Ok(())
}

/// Empty if the agent hasn't used this harness.
pub(crate) fn session(connection: &Connection, agent: AgentId, harness: &str) -> Result<HarnessSession> {
    let sql = "SELECT session, seen, tokens FROM agents_harnesses WHERE agent = ?1 AND harness = ?2";
    let row = |row: &Row<'_>| {
        Ok(HarnessSession {
            session: row.get("session")?,
            seen: row.get("seen")?,
            tokens: row.get("tokens")?,
        })
    };
    Ok(one(connection, sql, [&agent.to_string(), harness], row)?.unwrap_or_default())
}

pub(crate) fn save_session(
    connection: &Connection,
    agent: AgentId,
    harness: &str,
    now: &HarnessSession,
) -> Result<()> {
    connection.execute(
        "UPDATE agents_harnesses SET session = ?3, seen = ?4, tokens = ?5 WHERE agent = ?1 AND harness = ?2",
        params![agent.to_string(), harness, now.session, now.seen, now.tokens],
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
        "UPDATE agents_harnesses SET offered_settings = ?4
         WHERE agent = ?1 AND harness = ?3 AND offered_settings IS NOT ?4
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

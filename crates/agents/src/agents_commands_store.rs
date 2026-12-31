//! The commands that harnesses offered.

use huxflux_kernel::{AgentId, FileHash, MachineId, RepositoryId, Result};
use huxflux_protocol::OfferedCommand;
use rusqlite::{Connection, Row, params};

use crate::{
    agents_rows::parsed,
    agents_store::{many, one},
};

/// Where a harness runs. Its commands depend on all three.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place<'a> {
    pub(crate) machine: MachineId,
    pub(crate) harness: &'a str,
    pub(crate) repository: Option<RepositoryId>,
}

impl Place<'_> {
    fn repository(&self) -> String {
        self.repository.map(|id| id.to_string()).unwrap_or_default()
    }
}

/// A list, and when it was seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) commands: Vec<OfferedCommand>,
    pub(crate) at_ms: i64,
}

fn seen_row(row: &Row<'_>) -> rusqlite::Result<Seen> {
    Ok(Seen { commands: parsed(row, "commands")?.unwrap_or_default(), at_ms: row.get("at_ms")? })
}

/// False if the agent had the same ones before.
pub(crate) fn save(
    connection: &Connection,
    agent: AgentId,
    place: Place<'_>,
    commands: &[OfferedCommand],
    now_ms: i64,
) -> Result<bool> {
    let list = serde_json::to_string(commands)?;
    let hash = FileHash::of(list.as_bytes()).to_string();
    let sql = "INSERT INTO agents_command_lists (hash, commands) VALUES (?1, ?2) ON CONFLICT DO NOTHING";
    connection.execute(sql, [&hash, &list])?;
    let sql = "SELECT commands FROM agents_harnesses WHERE agent = ?1 AND harness = ?2";
    let own = |row: &Row<'_>| row.get::<_, Option<String>>(0);
    let before = one(connection, sql, [&agent.to_string(), place.harness], own)?.flatten();
    connection.execute(
        "UPDATE agents_harnesses SET commands = ?3, commands_seen_at_ms = ?4 WHERE agent = ?1 AND harness = ?2",
        params![agent.to_string(), place.harness, hash, now_ms],
    )?;
    connection.execute(
        "INSERT INTO agents_command_places (machine, harness, repository, commands, seen_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT DO UPDATE SET commands = excluded.commands, seen_at_ms = excluded.seen_at_ms",
        params![place.machine.to_string(), place.harness, place.repository(), hash, now_ms],
    )?;
    if before.as_ref() == Some(&hash) {
        return Ok(false);
    }
    forget_unused(connection)?;
    Ok(true)
}

fn forget_unused(connection: &Connection) -> Result<()> {
    let sql = "DELETE FROM agents_command_lists WHERE
               NOT EXISTS (SELECT 1 FROM agents_harnesses WHERE commands = agents_command_lists.hash)
               AND NOT EXISTS (SELECT 1 FROM agents_command_places WHERE commands = agents_command_lists.hash)";
    connection.execute(sql, [])?;
    Ok(())
}

pub(crate) fn of_agent(connection: &Connection, agent: AgentId, harness: &str) -> Result<Option<Seen>> {
    let sql = "SELECT l.commands, h.commands_seen_at_ms AS at_ms FROM agents_harnesses h
               JOIN agents_command_lists l ON l.hash = h.commands WHERE h.agent = ?1 AND h.harness = ?2";
    one(connection, sql, [&agent.to_string(), harness], seen_row)
}

const PLACES: &str = "SELECT l.commands, p.seen_at_ms AS at_ms FROM agents_command_places p
                      JOIN agents_command_lists l ON l.hash = p.commands WHERE p.machine = ?1 AND p.harness = ?2";

pub(crate) fn of_place(connection: &Connection, place: Place<'_>) -> Result<Option<Seen>> {
    let sql = format!("{PLACES} AND p.repository = ?3");
    let key = [&place.machine.to_string(), place.harness, &place.repository()];
    one(connection, &sql, key, seen_row)
}

/// The newest from this machine, whatever repository it was in.
pub(crate) fn of_machine(connection: &Connection, place: Place<'_>) -> Result<Option<Seen>> {
    let sql = format!("{PLACES} ORDER BY p.seen_at_ms DESC, p.repository LIMIT 1");
    Ok(many(connection, &sql, [&place.machine.to_string(), place.harness], seen_row)?.pop())
}

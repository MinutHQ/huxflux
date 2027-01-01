use std::collections::BTreeSet;

use huxflux_kernel::{AgentId, CommandId, MachineId, Result, TurnId, VersionId};
use rusqlite::{Connection, Row, params};

use crate::{
    agents_rows::{id, parsed},
    agents_seat::Seat,
    agents_store::{many, one},
    agents_versions::{PastTurn, SavedVersion, Target},
};

/// Waits for the machine, and then becomes the version `id`.
pub(crate) struct Move {
    pub(crate) agent: AgentId,
    pub(crate) version: VersionId,
    pub(crate) target: Target,
}

fn turn_row(row: &Row<'_>) -> rusqlite::Result<PastTurn> {
    let (first, last): (Option<u64>, Option<u64>) = (row.get("first")?, row.get("last")?);
    Ok(PastTurn {
        id: id(row, "id")?,
        message: id(row, "message")?,
        hidden: row.get("hidden")?,
        saved: row.get("saved")?,
        seat: Seat { harness: row.get("harness")?, account: id(row, "account")? },
        session: row.get("session")?,
        cursor: row.get("cursor")?,
        tokens: row.get("tokens")?,
        entries: first.zip(last),
    })
}

fn version_row(row: &Row<'_>) -> rusqlite::Result<SavedVersion> {
    Ok(SavedVersion {
        id: id(row, "id")?,
        turns: parsed(row, "turns")?.unwrap_or_default(),
        sessions: parsed(row, "sessions")?.unwrap_or_default(),
        saved: row.get("saved")?,
        left_at_ms: row.get("left_at_ms")?,
    })
}

/// Every turn of the agent, oldest first.
pub(crate) fn turns(connection: &Connection, agent: AgentId) -> Result<Vec<PastTurn>> {
    let sql = "SELECT t.*, e.first, e.last FROM agents_turns t LEFT JOIN
               (SELECT turn, min(position) AS first, max(position) AS last FROM agents_entries
                WHERE agent = ?1 AND kind <> 'copied' GROUP BY turn) e ON e.turn = t.id
               WHERE t.agent = ?1 ORDER BY t.id";
    many(connection, sql, [agent.to_string()], turn_row)
}

pub(crate) fn show_only(connection: &Connection, agent: AgentId, turns: &BTreeSet<TurnId>) -> Result<()> {
    connection.execute(
        "UPDATE agents_turns SET hidden = id NOT IN (SELECT value FROM json_each(?2)) WHERE agent = ?1",
        [agent.to_string(), serde_json::to_string(turns)?],
    )?;
    Ok(())
}

pub(crate) fn set_saved(connection: &Connection, turn: TurnId) -> Result<()> {
    connection.execute("UPDATE agents_turns SET saved = 1 WHERE id = ?1", [turn.to_string()])?;
    Ok(())
}

/// The turn is over, and the harness can go on from here later.
pub(crate) fn save_end(connection: &Connection, turn: TurnId, cursor: &str) -> Result<()> {
    connection.execute(
        "UPDATE agents_turns SET cursor = ?2, (session, tokens) =
            (SELECT s.session, s.tokens FROM agents_sessions s WHERE s.agent = agents_turns.agent
             AND s.harness = agents_turns.harness AND s.account = agents_turns.account)
         WHERE id = ?1",
        [&turn.to_string(), cursor],
    )?;
    Ok(())
}

pub(crate) fn add_version(connection: &Connection, agent: AgentId, version: &SavedVersion) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_versions (id, agent, turns, sessions, saved, left_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            version.id.to_string(),
            agent.to_string(),
            serde_json::to_string(&version.turns)?,
            serde_json::to_string(&version.sessions)?,
            version.saved,
            version.left_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn version(
    connection: &Connection,
    agent: AgentId,
    id: VersionId,
) -> Result<Option<SavedVersion>> {
    let sql = "SELECT * FROM agents_versions WHERE agent = ?1 AND id = ?2";
    one(connection, sql, [agent.to_string(), id.to_string()], version_row)
}

/// Newest first.
pub(crate) fn versions(connection: &Connection, agent: AgentId) -> Result<Vec<SavedVersion>> {
    let sql = "SELECT * FROM agents_versions WHERE agent = ?1 ORDER BY id DESC";
    many(connection, sql, [agent.to_string()], version_row)
}

pub(crate) fn remove_version(connection: &Connection, id: VersionId) -> Result<()> {
    connection.execute("DELETE FROM agents_versions WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub(crate) fn add_move(connection: &Connection, new: &Move, command: CommandId) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_moves (agent, version, target, command) VALUES (?1, ?2, ?3, ?4)",
        [
            new.agent.to_string(),
            new.version.to_string(),
            serde_json::to_string(&new.target)?,
            command.to_string(),
        ],
    )?;
    Ok(())
}

pub(crate) fn is_moving(connection: &Connection, agent: AgentId) -> Result<bool> {
    let sql = "SELECT 1 FROM agents_moves WHERE agent = ?1";
    Ok(one(connection, sql, [agent.to_string()], |_| Ok(()))?.is_some())
}

/// Returns the move that this command was for, and forgets it.
pub(crate) fn take_move(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<Move>> {
    let sql = "SELECT v.* FROM agents_moves v JOIN agents a ON a.id = v.agent
               WHERE v.command = ?1 AND a.machine = ?2";
    let row = |row: &Row<'_>| {
        let target = parsed(row, "target")?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        Ok(Move { agent: id(row, "agent")?, version: id(row, "version")?, target })
    };
    let found = one(connection, sql, [command.to_string(), machine.to_string()], row)?;
    if let Some(found) = &found {
        connection.execute("DELETE FROM agents_moves WHERE agent = ?1", [found.agent.to_string()])?;
    }
    Ok(found)
}

/// Sessions and files belong to a folder. In another one, only what was said is left of earlier moments.
pub(crate) fn forget_places(connection: &Connection, agent: AgentId) -> Result<()> {
    let turns = "UPDATE agents_turns SET saved = 0, session = NULL, cursor = NULL WHERE agent = ?1";
    connection.execute(turns, [agent.to_string()])?;
    let versions = "UPDATE agents_versions SET saved = 0, sessions = '{}' WHERE agent = ?1";
    connection.execute(versions, [agent.to_string()])?;
    Ok(())
}

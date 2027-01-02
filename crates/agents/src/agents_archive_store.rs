use huxflux_kernel::{AgentId, Error, Result};
use rusqlite::{Connection, Row, params};

use crate::agents_store::{many, one};

const DELETED_NAME: &str = "Deleted chat";

/// How far the deletion of an agent is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Deletion {
    /// Until nothing of it runs.
    Waits,
    /// Its machine removes the workspace.
    Removes,
}

impl Deletion {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Waits => "waits",
            Self::Removes => "removes",
        }
    }
}

pub(crate) fn is_archived(connection: &Connection, agent: AgentId) -> Result<bool> {
    let sql = "SELECT archived_at_ms IS NOT NULL AS it FROM agents WHERE id = ?1";
    Ok(one(connection, sql, [agent.to_string()], |row| row.get("it"))?.unwrap_or_default())
}

pub(crate) fn is_kept(connection: &Connection, agent: AgentId) -> Result<bool> {
    let sql = "SELECT 1 FROM agents WHERE id = ?1 AND deleted_at_ms IS NULL";
    Ok(one(connection, sql, [agent.to_string()], |_| Ok(()))?.is_some())
}

pub(crate) fn save_archived(connection: &Connection, agent: AgentId, at_ms: Option<i64>) -> Result<()> {
    let sql = "UPDATE agents SET archived_at_ms = ?2, went_with_repository = 0, is_merged = 0 WHERE id = ?1";
    connection.execute(sql, params![agent.to_string(), at_ms])?;
    Ok(())
}

pub(crate) fn went_with_repository(connection: &Connection, agent: AgentId) -> Result<bool> {
    let sql = "SELECT went_with_repository AND deletion IS NULL AS it FROM agents WHERE id = ?1";
    Ok(one(connection, sql, [agent.to_string()], |row| row.get("it"))?.unwrap_or_default())
}

pub(crate) fn save_went_with_repository(connection: &Connection, agent: AgentId) -> Result<()> {
    let sql = "UPDATE agents SET went_with_repository = 1 WHERE id = ?1";
    connection.execute(sql, [agent.to_string()])?;
    Ok(())
}

pub(crate) fn is_pinned(connection: &Connection, agent: AgentId) -> Result<bool> {
    let sql = "SELECT pinned_at_ms IS NOT NULL AS it FROM agents WHERE id = ?1";
    Ok(one(connection, sql, [agent.to_string()], |row| row.get("it"))?.unwrap_or_default())
}

pub(crate) fn save_pinned(connection: &Connection, agent: AgentId, at_ms: Option<i64>) -> Result<()> {
    let sql = "UPDATE agents SET pinned_at_ms = ?2 WHERE id = ?1";
    connection.execute(sql, params![agent.to_string(), at_ms])?;
    Ok(())
}

/// With whether changes may be lost.
pub(crate) fn deletion(connection: &Connection, agent: AgentId) -> Result<Option<(Deletion, bool)>> {
    let read = |row: &Row<'_>| {
        let deletion = match row.get::<_, Option<String>>("deletion")?.as_deref() {
            Some("removes") => Deletion::Removes,
            Some(_) => Deletion::Waits,
            None => return Ok(None),
        };
        Ok(Some((deletion, row.get("discards_changes")?)))
    };
    let sql = "SELECT deletion, discards_changes FROM agents WHERE id = ?1";
    Ok(one(connection, sql, [agent.to_string()], read)?.flatten())
}

pub(crate) fn save_deletion(
    connection: &Connection,
    agent: AgentId,
    deletion: Option<(Deletion, bool)>,
) -> Result<()> {
    let discards = deletion.is_some_and(|(_, discards)| discards);
    let deletion = deletion.map(|(deletion, _)| deletion.as_str());
    let sql = "UPDATE agents SET deletion = ?2, discards_changes = ?3 WHERE id = ?1";
    connection.execute(sql, params![agent.to_string(), deletion, discards])?;
    Ok(())
}

/// Everything that uses a file of this chat.
pub(crate) fn uses_files(connection: &Connection, agent: AgentId) -> Result<Vec<String>> {
    let sql = "SELECT id FROM agents_messages WHERE agent = ?1
               UNION SELECT id FROM agents_entries WHERE agent = ?1
               UNION SELECT id FROM agents_files WHERE agent = ?1";
    many(connection, sql, [agent.to_string()], |row| row.get("id"))
}

/// Deletes the conversation and everything else that was said. What it used still counts.
pub(crate) fn wipe(connection: &Connection, agent: AgentId, now_ms: i64) -> Result<()> {
    let id = agent.to_string();
    for table in [
        // Before the turns, which messages refer to.
        "agents_messages",
        "agents_turns",
        "agents_entries",
        "agents_files",
        "agents_versions",
        "agents_moves",
        "agents_sessions",
        "agents_usage_limits",
        "agents_name_requests",
        "agents_secrets",
        "agents_to_bots",
        "agents_mentions",
        "agents_emoji",
        "agents_pins",
    ] {
        connection.execute(&format!("DELETE FROM {table} WHERE agent = ?1"), [&id])?;
    }
    let sql = "UPDATE agents_harnesses SET settings = '{}', commands = NULL, commands_seen_at_ms = NULL
               WHERE agent = ?1";
    connection.execute(sql, [&id])?;
    let changed = connection.execute(
        "UPDATE agents SET name = ?2, name_source = 'user', chosen_because = NULL, pinned_at_ms = NULL,
             deletion = NULL, deleted_at_ms = ?3, went_with_repository = 0, archived_at_ms = coalesce(archived_at_ms, ?3)
         WHERE id = ?1",
        params![id, DELETED_NAME, now_ms],
    )?;
    if changed == 1 { Ok(()) } else { Err(Error::internal(std::io::Error::other("no such agent"))) }
}

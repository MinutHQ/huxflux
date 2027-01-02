//! Who else gets an artifact, and what is left of one.

use huxflux_commonartifacts::Rights;
use huxflux_kernel::{ArtifactId, ProjectId, Result};
use huxflux_policy::Subject;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    artifacts_access::Given,
    artifacts_store::{id, json, many, maybe_id},
};

/// The most the user gave this agent, by itself or in its project.
pub(crate) fn given(connection: &Connection, id: ArtifactId, to: Subject) -> Result<Option<Given>> {
    let sql = "SELECT max(can_write) FROM artifacts_given WHERE artifact = ?1 AND receiver IN (?2, ?3)";
    let project = to.project.map(|project| project.to_string());
    let values = params![id.to_string(), to.agent.to_string(), project];
    let found: Option<bool> = connection.prepare_cached(sql)?.query_row(values, |row| row.get(0))?;
    Ok(found.map(|can_write| if can_write { Given::Write } else { Given::Read }))
}

pub(crate) fn give(
    connection: &Connection,
    id: ArtifactId,
    receiver: &str,
    given: Option<Given>,
) -> Result<()> {
    let id = id.to_string();
    let Some(given) = given else {
        let sql = "DELETE FROM artifacts_given WHERE artifact = ?1 AND receiver = ?2";
        connection.execute(sql, [id.as_str(), receiver])?;
        return Ok(());
    };
    let sql = "INSERT INTO artifacts_given (artifact, receiver, can_write) VALUES (?1, ?2, ?3)
               ON CONFLICT DO UPDATE SET can_write = excluded.can_write";
    connection.execute(sql, params![id, receiver, given == Given::Write])?;
    Ok(())
}

/// Who has it, and whether they can write.
pub(crate) fn receivers(connection: &Connection, id: ArtifactId) -> Result<Vec<(String, bool)>> {
    let sql = "SELECT receiver, can_write FROM artifacts_given WHERE artifact = ?1 ORDER BY receiver";
    many(connection, sql, [id.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))
}

/// The user has decided, so the system that pushed it has no say anymore.
pub(crate) fn set_agents(connection: &Connection, id: ArtifactId, agents: &Rights) -> Result<()> {
    let sql = "UPDATE artifacts SET agents = ?2, pushed_by = NULL WHERE id = ?1";
    connection.execute(sql, [id.to_string(), serde_json::to_string(agents)?])?;
    Ok(())
}

pub(crate) fn set_home_agents(connection: &Connection, id: ArtifactId, agents: &Rights) -> Result<()> {
    let sql = "UPDATE artifacts SET home_agents = ?2 WHERE id = ?1";
    connection.execute(sql, [id.to_string(), serde_json::to_string(agents)?])?;
    Ok(())
}

pub(crate) struct Deleted {
    /// Whether agents could see it.
    pub(crate) agents: bool,
    pub(crate) project: Option<ProjectId>,
}

pub(crate) fn deleted(connection: &Connection, id: ArtifactId) -> Result<Option<Deleted>> {
    let read = |row: &Row<'_>| Ok(Deleted { agents: row.get("agents")?, project: maybe_id(row, "project")? });
    let sql = "SELECT * FROM artifacts_deleted WHERE id = ?1";
    Ok(connection.query_row(sql, [id.to_string()], read).optional()?)
}

pub(crate) fn deleted_with_key(connection: &Connection, key: &str) -> Result<Option<ArtifactId>> {
    let sql = "SELECT id FROM artifacts_deleted WHERE key = ?1";
    Ok(many(connection, sql, [key], |row| id(row, "id"))?.pop())
}

/// Makes the IDs of people different in each artifact.
pub(crate) fn secret(connection: &Connection) -> Result<String> {
    Ok(connection.prepare_cached("SELECT secret FROM artifacts_secret")?.query_row([], |row| row.get(0))?)
}

#[derive(Clone, Debug)]
pub(crate) struct SavedSettings {
    pub(crate) max_mb: u32,
    pub(crate) hidden: Vec<String>,
    pub(crate) name: String,
}

pub(crate) fn settings(connection: &Connection) -> Result<Option<SavedSettings>> {
    let read = |row: &Row<'_>| {
        let hidden = json(row, "hidden")?.unwrap_or_default();
        Ok(SavedSettings { max_mb: row.get("max_mb")?, hidden, name: row.get("name")? })
    };
    Ok(many(connection, "SELECT * FROM artifacts_settings", [], read)?.pop())
}

pub(crate) fn save_settings(connection: &Connection, new: &SavedSettings) -> Result<()> {
    let sql = "INSERT INTO artifacts_settings (one, max_mb, hidden, name) VALUES (1, ?1, ?2, ?3)
               ON CONFLICT DO UPDATE SET max_mb = excluded.max_mb, hidden = excluded.hidden, name = excluded.name";
    connection.execute(sql, params![new.max_mb, serde_json::to_string(&new.hidden)?, new.name])?;
    Ok(())
}

/// Remembers that it was there, and whether agents could see it.
pub(crate) fn remove(connection: &Connection, id: ArtifactId, agents: bool, now_ms: i64) -> Result<()> {
    let sql = "INSERT INTO artifacts_deleted (id, key, agents, project, deleted_at_ms)
               SELECT id, key, ?2, project, ?3 FROM artifacts WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), agents, now_ms])?;
    connection.execute("DELETE FROM artifacts WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

/// What the user gave this agent or its project.
pub(crate) fn given_to(connection: &Connection, to: Subject) -> Result<Vec<ArtifactId>> {
    let sql =
        "SELECT DISTINCT artifact FROM artifacts_given WHERE receiver IN (?1, ?2) ORDER BY artifact DESC";
    let (agent, project) = (to.agent.to_string(), to.project.map(|id| id.to_string()));
    many(connection, sql, params![agent, project], |row| id(row, "artifact"))
}

/// Of what came from another home, only what was made here is left. This hub is its home now.
pub(crate) fn make_own(connection: &Connection, id: ArtifactId) -> Result<()> {
    let sql = "UPDATE artifacts SET origin = 'received' WHERE id = ?1 AND origin = 'elsewhere'";
    connection.execute(sql, [id.to_string()])?;
    Ok(())
}

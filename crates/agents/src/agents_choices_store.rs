use huxflux_kernel::{AgentId, ProjectId, Result};
use rusqlite::{Connection, params};

use crate::{agents_choices::Choices, agents_rows::parsed, agents_store::one};

fn key(project: Option<ProjectId>) -> String {
    project.map(|project| project.to_string()).unwrap_or_default()
}

pub(crate) fn choices(connection: &Connection, project: Option<ProjectId>) -> Result<Option<Choices>> {
    let sql = "SELECT choices FROM agents_choices WHERE project = ?1";
    Ok(one(connection, sql, [key(project)], |row| parsed(row, "choices"))?.flatten())
}

pub(crate) fn save_choices(
    connection: &Connection,
    project: Option<ProjectId>,
    choices: &Choices,
) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO agents_choices (project, choices) VALUES (?1, ?2)";
    connection.execute(sql, params![key(project), serde_json::to_string(choices)?])?;
    Ok(())
}

pub(crate) fn save_reason(connection: &Connection, agent: AgentId, reason: Option<&str>) -> Result<()> {
    let sql = "UPDATE agents SET chosen_because = ?2 WHERE id = ?1";
    connection.execute(sql, params![agent.to_string(), reason])?;
    Ok(())
}

use huxflux_kernel::{AgentId, ConnectionId, ProjectId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::agents_limits::{Limits, Tokens};

pub(crate) fn limits(connection: &Connection, project: ProjectId) -> Result<Option<Limits>> {
    let read = |row: &Row<'_>| {
        Ok(Limits { workers: row.get("workers")?, tokens: row.get("tokens")?, paused: row.get("paused")? })
    };
    let sql = "SELECT * FROM agents_limits WHERE project = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([project.to_string()], read).optional()?)
}

pub(crate) fn save_limits(connection: &Connection, project: ProjectId, limits: Limits) -> Result<()> {
    connection.execute(
        "INSERT OR REPLACE INTO agents_limits (project, workers, tokens, paused) VALUES (?1, ?2, ?3, ?4)",
        params![project.to_string(), limits.workers, limits.tokens, limits.paused],
    )?;
    Ok(())
}

pub(crate) fn add_tokens(
    connection: &Connection,
    agent: AgentId,
    project: Option<ProjectId>,
    used: Tokens,
) -> Result<()> {
    let project = project.map(|project| project.to_string()).unwrap_or_default();
    connection.execute(
        "INSERT INTO agents_tokens (agent, project, new, cached) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (agent, project) DO UPDATE SET new = new + excluded.new, cached = cached + excluded.cached",
        params![agent.to_string(), project, used.new, used.cached],
    )?;
    Ok(())
}

const SUM: &str =
    "SELECT coalesce(sum(new), 0) AS new, coalesce(sum(cached), 0) AS cached FROM agents_tokens";

fn sum(row: &Row<'_>) -> rusqlite::Result<Tokens> {
    Ok(Tokens { new: row.get("new")?, cached: row.get("cached")? })
}

pub(crate) fn tokens_of_project(connection: &Connection, project: ProjectId) -> Result<Tokens> {
    let sql = format!("{SUM} WHERE project = ?1");
    Ok(connection.prepare_cached(&sql)?.query_row([project.to_string()], sum)?)
}

/// By everything that was started for this outside agent.
pub(crate) fn tokens_of_connection(connection: &Connection, id: ConnectionId) -> Result<Tokens> {
    let sql = format!("{SUM} WHERE agent IN (SELECT id FROM agents WHERE connection = ?1)");
    Ok(connection.prepare_cached(&sql)?.query_row([id.to_string()], sum)?)
}

pub(crate) fn tokens_of_agent(connection: &Connection, agent: AgentId) -> Result<Tokens> {
    let sql = format!("{SUM} WHERE agent = ?1");
    Ok(connection.prepare_cached(&sql)?.query_row([agent.to_string()], sum)?)
}

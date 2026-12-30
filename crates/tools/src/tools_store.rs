use huxflux_kernel::{AgentId, ProjectId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::tools_model::Role;

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn membership_row(row: &Row<'_>) -> rusqlite::Result<(Role, Option<ProjectId>)> {
    let text: String = row.get("role")?;
    let role = Role::ALL.into_iter().find(|role| role.as_str() == text);
    let role = role.ok_or_else(|| broken(std::io::Error::other(format!("unknown role {text}"))))?;
    let project: Option<String> = row.get("project")?;
    Ok((role, project.map(|project| project.parse()).transpose().map_err(broken)?))
}

pub(crate) fn membership(
    connection: &Connection,
    agent: AgentId,
) -> Result<Option<(Role, Option<ProjectId>)>> {
    let sql = "SELECT role, project FROM tools_agents WHERE agent = ?1";
    Ok(connection.query_row(sql, [agent.to_string()], membership_row).optional()?)
}

pub(crate) fn members(connection: &Connection, project: ProjectId) -> Result<Vec<(AgentId, Role)>> {
    let read = |row: &Row<'_>| {
        let agent: String = row.get("agent")?;
        Ok((agent.parse().map_err(broken)?, membership_row(row)?.0))
    };
    let sql = "SELECT agent, role, project FROM tools_agents WHERE project = ?1 ORDER BY agent";
    let mut query = connection.prepare_cached(sql)?;
    let found = query.query_map([project.to_string()], read)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn save_membership(
    connection: &Connection,
    agent: AgentId,
    role: Role,
    project: Option<ProjectId>,
) -> Result<()> {
    connection.execute(
        "INSERT INTO tools_agents (agent, role, project) VALUES (?1, ?2, ?3)
         ON CONFLICT (agent) DO UPDATE SET role = excluded.role, project = excluded.project",
        params![agent.to_string(), role.as_str(), project.map(|project| project.to_string())],
    )?;
    Ok(())
}

pub(crate) fn agent_with_token(connection: &Connection, hash: &str) -> Result<Option<AgentId>> {
    let sql = "SELECT agent FROM tools_agents WHERE token_hash = ?1";
    let agent: Option<String> = connection.query_row(sql, [hash], |row| row.get(0)).optional()?;
    Ok(agent.map(|agent| agent.parse()).transpose().map_err(broken)?)
}

pub(crate) fn save_token_hash(connection: &Connection, agent: AgentId, hash: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO tools_agents (agent, token_hash) VALUES (?1, ?2)
         ON CONFLICT (agent) DO UPDATE SET token_hash = excluded.token_hash",
        params![agent.to_string(), hash],
    )?;
    Ok(())
}

pub(crate) fn offered(connection: &Connection, role: Role) -> Result<Vec<String>> {
    let mut query =
        connection.prepare_cached(
            "SELECT name FROM tools_offered WHERE role = ?1 AND name NOT IN (SELECT name FROM tools_off) ORDER BY name",
        )?;
    let names = query.query_map([role.as_str()], |row| row.get(0))?;
    Ok(names.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn clear_offered(connection: &Connection) -> Result<()> {
    connection.execute("DELETE FROM tools_offered", [])?;
    Ok(())
}

pub(crate) fn add_offered(connection: &Connection, role: Role, name: &str) -> Result<()> {
    let sql = "INSERT INTO tools_offered (role, name) VALUES (?1, ?2)";
    connection.execute(sql, params![role.as_str(), name])?;
    Ok(())
}

pub(crate) fn is_off(connection: &Connection, name: &str) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM tools_off WHERE name = ?1)";
    Ok(connection.prepare_cached(sql)?.query_row([name], |row| row.get(0))?)
}

pub(crate) fn off(connection: &Connection) -> Result<Vec<String>> {
    let mut query = connection.prepare_cached("SELECT name FROM tools_off")?;
    Ok(query.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn set_off(connection: &Connection, name: &str, off: bool) -> Result<()> {
    let sql = if off {
        "INSERT INTO tools_off (name) VALUES (?1) ON CONFLICT DO NOTHING"
    } else {
        "DELETE FROM tools_off WHERE name = ?1"
    };
    connection.execute(sql, [name])?;
    Ok(())
}

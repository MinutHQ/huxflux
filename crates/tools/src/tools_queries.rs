use std::collections::BTreeMap;

use huxflux_access::hash_token;
use huxflux_kernel::{AgentId, Error, ErrorKind, ProjectId, Result};
use huxflux_policy::Subject;
use rusqlite::Connection;

use crate::{
    tools_model::{Identity, Role},
    tools_registry::Tools,
    tools_store,
};

/// What the agent is, and in which project.
pub fn role(connection: &Connection, agent: AgentId) -> Result<(Role, Option<ProjectId>)> {
    Ok(tools_store::membership(connection, agent)?.unwrap_or((Role::Worker, None)))
}

/// Of everyone who has one. The others are workers without a project.
pub fn roles(connection: &Connection) -> Result<BTreeMap<AgentId, (Role, Option<ProjectId>)>> {
    tools_store::memberships(connection)
}

/// Everyone in the project, also those that have ended.
pub fn members(connection: &Connection, project: ProjectId) -> Result<Vec<(AgentId, Role)>> {
    tools_store::members(connection, project)
}

/// The names of the tools that an agent has now, in a fixed order.
pub fn tool_names(connection: &Connection, agent: AgentId) -> Result<Vec<String>> {
    let (role, project) = role(connection, agent)?;
    let mut names = tools_store::offered(connection, role)?;
    names.extend(tools_store::added(connection, role, project)?.into_iter().map(|(_, tool)| tool.name));
    Ok(names)
}

/// Whether the user lets agents have this tool.
pub fn is_on(connection: &Connection, name: &str) -> Result<bool> {
    Ok(!tools_store::is_off(connection, name)?)
}

/// The agent that a token belongs to.
pub(crate) fn authenticate(connection: &Connection, tools: &Tools, token: &str) -> Result<Identity> {
    let unknown = || {
        let text = "This token belongs to no agent that is still active.";
        Error::new(ErrorKind::Unauthenticated, "unknown_agent", text)
    };
    let agent = tools_store::agent_with_token(connection, &hash_token(token))?.ok_or_else(unknown)?;
    if !(tools.is_active)(connection, agent)? {
        return Err(unknown());
    }
    let (role, project) = tools_store::membership(connection, agent)?.ok_or_else(unknown)?;
    Ok(Identity { subject: Subject { agent, project }, role })
}

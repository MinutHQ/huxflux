use huxflux_kernel::{AgentId, Result};
use huxflux_policy::{Scope, Subject};
use huxflux_profiles::{AccessInfo, access_in, limits_of};
use huxflux_protocol::Limits;
use huxflux_tools::role;
use rusqlite::Connection;

use crate::{agents_model::agent_not_found, agents_store};

fn subject(connection: &Connection, agent: AgentId) -> Result<Subject> {
    Ok(Subject { agent, project: role(connection, agent)?.1 })
}

/// What the agent's programs can reach on its machine. Checks of its work get the same.
pub fn reach(connection: &Connection, agent: AgentId) -> Result<Limits> {
    limits_of(connection, subject(connection, agent)?)
}

pub fn access(connection: &Connection, agent: AgentId) -> Result<AccessInfo> {
    agents_store::agent(connection, agent)?.ok_or_else(agent_not_found)?;
    access_in(connection, Scope::Agent(agent), Some(subject(connection, agent)?))
}

use huxflux_kernel::{AgentId, Result};
use rusqlite::Connection;

use crate::{sites_model::AllowedSite, sites_store};

/// Where the user let this agent act as them, on any computer.
pub fn allowed_sites(connection: &Connection, agent: AgentId) -> Result<Vec<AllowedSite>> {
    // Fails if there is no such agent.
    huxflux_agents::agent(connection, agent)?;
    sites_store::sites(connection, agent)
}

use huxflux_access::hash_token;
use huxflux_kernel::{AgentId, Error, ErrorKind, Result};
use huxflux_policy::Subject;
use rusqlite::Connection;

use crate::{
    tools_model::{Identity, Role},
    tools_registry::Tools,
    tools_store,
};

/// The names of the tools that an agent has now, in a fixed order.
pub fn tool_names(connection: &Connection, agent: AgentId) -> Result<Vec<String>> {
    let role = tools_store::membership(connection, agent)?.map_or(Role::Worker, |(role, _)| role);
    tools_store::offered(connection, role)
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

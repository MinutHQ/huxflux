use huxflux_kernel::{AgentId, Error, FetchId, Result};
use huxflux_machines::send_command;
use huxflux_policy::Caller;
use huxflux_protocol::{FETCH_FILE, FetchFile};
use huxflux_store::Tx;
use huxflux_workspaces::{WorkspaceState, workspace};

use crate::{
    agents_files::publish,
    agents_files_store,
    agents_model::{AgentFile, agent_not_found},
    agents_store,
};

/// Gets a file that the agent made from its machine. It costs the agent nothing, because it isn't asked.
pub fn fetch_file(tx: &mut Tx<'_>, caller: Caller, agent: AgentId, path: &str) -> Result<FetchId> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), agent)?.ok_or_else(agent_not_found)?;
    let known = workspace(tx.connection(), agent.workspace)?;
    if known.is_none_or(|workspace| workspace.state != WorkspaceState::Ready) {
        return Err(Error::conflict("no_workspace", "The agent has no workspace to get files from."));
    }
    let fetch = FetchFile { workspace: agent.workspace, path: path.into() };
    let command = send_command(tx, agent.machine, FETCH_FILE, serde_json::to_value(fetch)?)?;
    let file =
        AgentFile { id: FetchId::generate(), agent: agent.id, path: path.into(), file: None, failure: None };
    agents_files_store::add(tx.connection(), &file, command)?;
    publish(tx, &file, Some(caller.name()))?;
    Ok(file.id)
}

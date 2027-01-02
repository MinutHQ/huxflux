use huxflux_kernel::{AgentId, Error, MachineId, Result};
use huxflux_machines::machines;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_workspaces::{WorkspaceState, begin_workspace, workspace};

use crate::{
    agents_archive_flow::check_not_deleting, agents_copies::let_read, agents_events::AgentEvent,
    agents_flow::go_on, agents_model::agent_not_found, agents_moving::move_to, agents_store,
    agents_versions_flow::check_not_moving,
};

/// For an agent whose machine or workspace is gone. It gets a new workspace on a machine that can get its repository,
/// with the work that was saved, and reads its whole conversation again.
pub fn continue_elsewhere(tx: &mut Tx<'_>, caller: Caller, id: AgentId, machine: MachineId) -> Result<()> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let all = machines(tx.connection())?;
    if !all.iter().any(|known| known.id == machine) {
        return Err(Error::not_found("machine_not_found", "There is no such machine."));
    }
    let state = workspace(tx.connection(), agent.workspace)?.map(|place| place.state);
    let is_here = all.iter().any(|known| known.id == agent.machine)
        && matches!(
            state,
            Some(WorkspaceState::Ready | WorkspaceState::Preparing | WorkspaceState::Removing)
        );
    if is_here {
        let text = "This worker still has its place. It goes on there when you write to it.";
        return Err(Error::conflict("still_there", text));
    }
    check_not_deleting(tx, id)?;
    check_not_moving(tx, id)?;
    move_to(tx, &agent, machine)?;
    let_read(tx, id, machine)?;
    // At once, because the user wants to see whether it works.
    begin_workspace(tx, agent.workspace)?;
    tx.publish(NewEvent::new(
        format!("agent:{id}"),
        Some(caller.name()),
        &AgentEvent::Moved { workspace: agent.workspace, repository: None, machine: Some(machine) },
    )?)?;
    go_on(tx, id)
}

use huxflux_kernel::{AgentId, Error, RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::role;
use huxflux_workspaces::{
    NewWorkspace, WorkspaceState, changed_files, create_workspace, remove_workspace, repositories, work_in,
    workspace,
};

use crate::{
    agents_archive_flow::check_not_deleting,
    agents_events::AgentEvent,
    agents_model::agent_not_found,
    agents_store,
    agents_turn::TurnState,
    agents_versions_flow::check_not_moving,
    agents_versions_store,
    commands::{create_agent::own_line, tell_agent::tell_agent},
};

/// For an agent that started in the wrong one. It keeps its conversation and gets a new workspace.
pub fn change_repository(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    repository: RepositoryId,
) -> Result<()> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let old = workspace(tx.connection(), agent.workspace)?;
    if old.as_ref().is_some_and(|old| old.repository == Some(repository)) {
        return Ok(());
    }
    check_not_deleting(tx, id)?;
    check_not_moving(tx, id)?;
    let turn = agents_store::active_turn(tx.connection(), id)?;
    if turn.is_some_and(|turn| turn.state != TurnState::Queued) {
        return Err(Error::conflict("agent_busy", "Stop the agent first."));
    }
    let has_work = !changed_files(tx.connection(), agent.workspace)?.files.is_empty()
        || !work_in(tx.connection(), agent.workspace)?.published.is_empty();
    if has_work {
        let text = "The agent has changes in its repository. Start another one instead.";
        return Err(Error::conflict("has_changes", text));
    }
    let all = repositories(tx.connection())?;
    let name = all.into_iter().find(|known| known.id == repository).map(|known| known.name);
    let (_, project) = role(tx.connection(), id)?;
    let line = Some(own_line(tx, id, &agent.name)?);
    let new = NewWorkspace { repository: Some(repository), line, project, ..NewWorkspace::default() };
    let new = create_workspace(tx, agent.machine, new)?;
    agents_store::move_to(tx.connection(), id, new)?;
    agents_versions_store::forget_places(tx.connection(), id)?;
    // Its machine refuses if there are changes that the hub doesn't know of. Then the folder stays.
    if old.is_some_and(|old| old.state != WorkspaceState::Removed) {
        remove_workspace(tx, caller, agent.workspace, false)?;
    }
    tx.publish(NewEvent::new(
        format!("agent:{id}"),
        Some(caller.name()),
        &AgentEvent::Moved { workspace: new, repository: Some(repository), machine: None },
    )?)?;
    if agents_store::has_worked(tx.connection(), id)? {
        let name = name.unwrap_or_default();
        let text = format!(
            "The user moved you to another repository: {name}. You are in a new folder now. Do there what you \
             were asked, and nothing in the earlier one."
        );
        tell_agent(tx, id, format!("agent:{id}"), text)?;
    }
    Ok(())
}

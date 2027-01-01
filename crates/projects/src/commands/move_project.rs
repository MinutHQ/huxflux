use huxflux_agents::{Activity, agent, stop_agent};
use huxflux_kernel::{Error, ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tools::members;

use crate::{
    projects_events::ProjectEvent,
    projects_flow::{find, save},
    projects_model::{ProjectRecord, ProjectState, project_not_found},
};

/// Starts, pauses, closes or reopens a project. An outside agent can only close its own. Closing also stops what runs. Nothing is deleted.
pub fn move_project(tx: &mut Tx<'_>, caller: Caller, id: ProjectId, to: ProjectState) -> Result<()> {
    let project = find(tx.connection(), id)?;
    if to == ProjectState::Closed && matches!(caller, Caller::Outside(_)) {
        // As if one of others didn't exist, so that nothing is given away.
        let is_own = project.created_by == caller.name();
        is_own.then_some(()).ok_or_else(project_not_found)?;
    } else {
        caller.require_user()?;
    }
    if project.state == to {
        return Ok(());
    }
    if !project.state.can_become(to) {
        let text = format!("A project that is {} can't become {}.", project.state.as_str(), to.as_str());
        return Err(Error::conflict("wrong_state", text));
    }
    if to == ProjectState::Active && project.workers.is_none() {
        return Err(Error::conflict("limits_missing", "Say first how many workers it can have at once."));
    }
    let is_answered = matches!((project.state, to), (ProjectState::Draft, _) | (_, ProjectState::Closed));
    let proposal = project.proposal.clone().filter(|_| !is_answered);
    let reached = if to == ProjectState::Closed { project.seen() } else { project.reached };
    save(tx, caller, &ProjectRecord { state: to, proposal, reached, ..project }, ProjectEvent::Changed)?;
    if to == ProjectState::Closed {
        for (member, _) in members(tx.connection(), id)? {
            // One that is queued has not started, and waits with its message.
            if !matches!(agent(tx.connection(), member)?.activity, Activity::Idle | Activity::Queued) {
                stop_agent(tx, caller, member)?;
            }
        }
    }
    Ok(())
}

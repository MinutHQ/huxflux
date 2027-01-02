//! When the place where agents work is gone. They go on in a new one, with their conversation and what was saved.

use huxflux_kernel::{MachineId, Result};
use huxflux_machines::{AccountPlace, default_account, withdraw_command};
use huxflux_store::Tx;
use huxflux_tools::role;
use huxflux_workspaces::{WorkspaceState, plan_again, workspace, workspaces_on};

use crate::{
    agents_archive_store::deletion,
    agents_earlier::say_gone,
    agents_flow::{change_turn, go_on},
    agents_model::AgentRecord,
    agents_reactions::lost,
    agents_store,
    agents_turn::{Change, TurnState},
    agents_versions_store,
    commands::create_agent::own_line,
};

/// The files of this machine are gone, or are about to be. Workspaces are made again once their agents have work.
/// An agent that began something at this time or later works with what is there now.
pub fn leave_machine(tx: &mut Tx<'_>, machine: MachineId, since_ms: i64) -> Result<()> {
    for place in workspaces_on(tx.connection(), machine)? {
        let Some(agent) = agents_store::agent_in(tx.connection(), place.id)? else { continue };
        // Its machine says that nothing is there, and then the chat goes.
        if deletion(tx.connection(), agent.id)?.is_some() {
            continue;
        }
        let began = agents_store::last_start_of(tx.connection(), agent.id)?;
        if place.state == WorkspaceState::Ready && began.is_none_or(|began| began < since_ms) {
            move_to(tx, &agent, machine)?;
            go_on(tx, agent.id)?;
        }
    }
    Ok(())
}

/// A turn that had begun has failed. One that nobody began waits for the new place. The workspace is planned there.
pub(crate) fn move_to(tx: &mut Tx<'_>, agent: &AgentRecord, machine: MachineId) -> Result<()> {
    let folder = workspace(tx.connection(), agent.workspace)?.and_then(|place| place.folder);
    let line = own_line(tx, agent.id, &agent.name)?;
    // First, so that nothing is sent to the old place when the turn ends.
    let has_files = plan_again(tx, agent.workspace, machine, &line)?;
    if let Some(turn) = agents_store::active_turn(tx.connection(), agent.id)?
        && turn.state != TurnState::Queued
    {
        if turn.state == TurnState::Starting && !turn.confirmed {
            if let Some(command) = agents_store::start_of(tx.connection(), turn.id)? {
                withdraw_command(tx, agent.machine, command)?;
            }
            change_turn(tx, &turn, Change::Returned, None)?;
        } else {
            lost(tx, &turn)?;
        }
    }
    // Accounts belong to a machine.
    let account = if machine == agent.machine {
        agent.account
    } else {
        let project = role(tx.connection(), agent.id)?.1;
        default_account(tx.connection(), machine, &agent.harness, AccountPlace { project, repository: None })?
    };
    agents_store::place_on(tx.connection(), agent, (machine, account))?;
    agents_versions_store::forget_places(tx.connection(), agent.id)?;
    say_gone(tx, agent.id, folder.as_deref(), has_files)
}

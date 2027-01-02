//! What the user lets the hub do by itself around the archive.

use huxflux_kernel::{AgentId, Result};
use huxflux_machines::{machines, send_command};
use huxflux_protocol::{STOP_PROGRAMS, StopPrograms};
use huxflux_store::Tx;
use huxflux_tools::role;
use huxflux_workspaces::{WorkspaceState, workspace};
use rusqlite::Connection;

use crate::{
    agents_archive_flow::put_away,
    agents_archive_store::is_pinned,
    agents_archiving::archiving,
    agents_archiving_store::{is_merged, save_merged},
    agents_model::{AgentRecord, Turn, agent_not_found},
    agents_store,
    agents_turn::TurnState,
    agents_usage_store, agents_versions_store,
};

/// Call it when the last open pull request of this agent was merged. It is archived now or after its turn, if the user
/// wants that.
pub fn work_merged(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    if !archiving(tx.connection())?.archive_merged {
        return Ok(());
    }
    if agents_store::active_turn(tx.connection(), agent)?.is_some() {
        return save_merged(tx.connection(), agent, true);
    }
    archive_if_done(tx, agent)
}

/// Call it when this agent has an open pull request again.
pub fn work_goes_on(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    save_merged(tx.connection(), agent, false)
}

/// After everything else that can follow from the end of a turn.
pub(crate) fn rest_after(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    // The user should see that something went wrong, or has stopped it to go on with something else.
    if turn.state != TurnState::Finished || !is_merged(tx.connection(), turn.agent)? {
        return Ok(());
    }
    if archiving(tx.connection())?.archive_merged { archive_if_done(tx, turn.agent) } else { Ok(()) }
}

fn archive_if_done(tx: &mut Tx<'_>, id: AgentId) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    if is_done(tx.connection(), &agent)? { put_away(tx, None, &agent) } else { Ok(()) }
}

fn is_done(connection: &Connection, agent: &AgentRecord) -> Result<bool> {
    // Who else started it may go on with it, and nobody can write to an archived chat but the user.
    let is_by_another = agent.started_by.is_some() || agent.connection.is_some();
    Ok(!is_by_another
        && role(connection, agent.id)?.1.is_none()
        && !is_pinned(connection, agent.id)?
        && agents_store::active_turn(connection, agent.id)?.is_none()
        && agents_store::waiting_messages(connection, agent.id)?.is_empty()
        && agents_usage_store::limit(connection, agent.id)?.is_none()
        && !agents_versions_store::is_moving(connection, agent.id)?)
}

/// Its machine does that once the turn has ended, also if it is off now.
pub(crate) fn stop_programs(tx: &mut Tx<'_>, agent: &AgentRecord) -> Result<()> {
    if !archiving(tx.connection())?.stop_programs {
        return Ok(());
    }
    let place = workspace(tx.connection(), agent.workspace)?;
    let is_there = place.is_some_and(|place| place.state == WorkspaceState::Ready)
        && machines(tx.connection())?.iter().any(|machine| machine.id == agent.machine);
    if is_there {
        let stop = StopPrograms { workspace: agent.workspace, agent: agent.id };
        send_command(tx, agent.machine, STOP_PROGRAMS, serde_json::to_value(stop)?)?;
    }
    Ok(())
}

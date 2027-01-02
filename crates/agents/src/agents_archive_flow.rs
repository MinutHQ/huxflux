//! Puts chats away, brings them back, and deletes them step by step.

use huxflux_files::stop_using;
use huxflux_kernel::{AgentId, Error, Result};
use huxflux_machines::{machines, send_command};
use huxflux_policy::Caller;
use huxflux_protocol::{Failure, STOP_TURN, StopTurn};
use huxflux_store::{NewEvent, Tx, forget_events};
use huxflux_tools::forget_token;
use huxflux_workspaces::{WorkspaceState, remove_workspace, workspace};

use crate::{
    agents_archive_store::{self, Deletion},
    agents_archiving_flow::stop_programs,
    agents_events::AgentEvent,
    agents_flow::change_turn,
    agents_model::{AgentRecord, agent_not_found},
    agents_store,
    agents_turn::{Change, TurnState},
    agents_usage_flow::close,
    agents_versions_store,
};

pub(crate) fn check_not_deleting(tx: &Tx<'_>, id: AgentId) -> Result<()> {
    if agents_archive_store::deletion(tx.connection(), id)?.is_none() {
        return Ok(());
    }
    Err(Error::conflict("being_deleted", "This chat is being deleted."))
}

pub(crate) fn publish(tx: &mut Tx<'_>, id: AgentId, by: Option<Caller>, event: &AgentEvent) -> Result<()> {
    tx.publish(NewEvent::new(format!("agent:{id}"), by.map(Caller::name), event)?)
}

/// Nothing starts from now on, and what runs is stopped.
pub(crate) fn put_away(tx: &mut Tx<'_>, by: Option<Caller>, agent: &AgentRecord) -> Result<()> {
    if agents_archive_store::is_archived(tx.connection(), agent.id)? {
        return Ok(());
    }
    let at_ms = tx.now().as_millisecond();
    // First, so that the end of its turn starts nothing.
    agents_archive_store::save_archived(tx.connection(), agent.id, Some(at_ms))?;
    end_work(tx, agent)?;
    stop_programs(tx, agent)?;
    publish(tx, agent.id, by, &AgentEvent::Archived { archived_at_ms: at_ms })
}

/// The same, until the repository is added again.
pub(crate) fn put_away_with_repository(tx: &mut Tx<'_>, caller: Caller, agent: &AgentRecord) -> Result<()> {
    if agents_archive_store::is_archived(tx.connection(), agent.id)? {
        return Ok(());
    }
    put_away(tx, Some(caller), agent)?;
    agents_archive_store::save_went_with_repository(tx.connection(), agent.id)
}

/// Only what runs, or what a usage limit interrupted. Messages in the queue are kept. False if there was nothing.
pub(crate) fn end_work(tx: &mut Tx<'_>, agent: &AgentRecord) -> Result<bool> {
    let Some(turn) = agents_store::active_turn(tx.connection(), agent.id)? else {
        // Only one of the two is there at a time.
        return Ok(close(tx, agent.id)?.is_some());
    };
    if !matches!(turn.state, TurnState::Queued | TurnState::Stopping) {
        let stop = serde_json::to_value(StopTurn { turn: turn.id })?;
        let command = send_command(tx, agent.machine, STOP_TURN, stop)?;
        agents_store::set_stop_command(tx.connection(), turn.id, command)?;
    }
    change_turn(tx, &turn, Change::StopRequested, None)?;
    Ok(true)
}

/// Call `go_on` after it, or send a message.
pub(crate) fn bring_back(tx: &mut Tx<'_>, caller: Caller, id: AgentId) -> Result<()> {
    check_not_deleting(tx, id)?;
    if !agents_archive_store::is_archived(tx.connection(), id)? {
        return Ok(());
    }
    agents_archive_store::save_archived(tx.connection(), id, None)?;
    publish(tx, id, Some(caller), &AgentEvent::Restored {})
}

/// The next step of a deletion. False if this agent isn't being deleted.
///
/// The conversation goes last. So if the machine finds unfinished work, the chat is still there.
pub(crate) fn go_on_deleting(tx: &mut Tx<'_>, id: AgentId) -> Result<bool> {
    let Some((deletion, discards)) = agents_archive_store::deletion(tx.connection(), id)? else {
        return Ok(false);
    };
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let has_machine = machines(tx.connection())?.iter().any(|machine| machine.id == agent.machine);
    let place = workspace(tx.connection(), agent.workspace)?.filter(|_| has_machine);
    let Some(place) = place else { return delete_chat(tx, &agent).map(|()| true) };
    match (place.state, deletion) {
        (WorkspaceState::Removed, _) => delete_chat(tx, &agent)?,
        (WorkspaceState::Removing, _) => {}
        (_, Deletion::Removes) => {
            agents_archive_store::save_deletion(tx.connection(), id, None)?;
            let failure = place.failure.unwrap_or_else(|| Failure {
                code: "not_removed".into(),
                message: "Its workspace could not be removed.".into(),
            });
            publish(tx, id, None, &AgentEvent::DeletingFailed { failure })?;
        }
        (_, Deletion::Waits) => {
            if agents_store::active_turn(tx.connection(), id)?.is_some()
                || agents_versions_store::is_moving(tx.connection(), id)?
            {
                return Ok(true);
            }
            let removes = Some((Deletion::Removes, discards));
            agents_archive_store::save_deletion(tx.connection(), id, removes)?;
            remove_workspace(tx, Caller::User, agent.workspace, discards)?;
            // What was never made is gone at once.
            let now = workspace(tx.connection(), agent.workspace)?;
            if now.is_none_or(|now| now.state == WorkspaceState::Removed) {
                delete_chat(tx, &agent)?;
            }
        }
    }
    Ok(true)
}

fn delete_chat(tx: &mut Tx<'_>, agent: &AgentRecord) -> Result<()> {
    for used_by in agents_archive_store::uses_files(tx.connection(), agent.id)? {
        stop_using(tx, &used_by)?;
    }
    forget_token(tx, agent.id)?;
    agents_archive_store::wipe(tx.connection(), agent.id, tx.now().as_millisecond())?;
    // They hold what was said.
    forget_events(tx, &format!("agent:{}", agent.id))?;
    publish(tx, agent.id, None, &AgentEvent::Deleted {})
}

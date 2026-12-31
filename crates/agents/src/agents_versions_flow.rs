//! Takes a conversation to another moment of it, and the files too if the user wants that.

use std::collections::BTreeSet;

use huxflux_kernel::{AgentId, CommandId, Error, MachineId, Result, TurnId, VersionId};
use huxflux_machines::{machines, send_command};
use huxflux_policy::Caller;
use huxflux_protocol::{COMMAND_DONE, Failure, RESTORE_FILES, RestoreFiles, RunnerEvent};
use huxflux_store::{NewEvent, Tx};
use serde_json::{Value, json};

use crate::{
    agents_flow::start_next,
    agents_harness_store,
    agents_model::agent_not_found,
    agents_reading_flow::read_up_to,
    agents_store, agents_usage_flow, agents_usage_store,
    agents_versions::{SavedVersion, Sessions, Target, switch},
    agents_versions_store::{self, Move},
};

/// Returns what the conversation as it is now is called from then on, if anything in it would be lost. With `files`, it happens once the machine has
/// changed them, and until then the agent starts nothing.
pub(crate) fn go_to(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    target: Target,
    files: bool,
) -> Result<Option<VersionId>> {
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    if agents_store::active_turn(tx.connection(), id)?.is_some() {
        return Err(Error::conflict("turn_running", "The agent is working. Stop it first."));
    }
    check_not_moving(tx, id)?;
    let new = Move { agent: id, version: VersionId::generate(), target };
    if !files {
        return arrive(tx, &new, false, Some(caller));
    }
    let saved = saved_files(tx, id, target)?;
    let known = machines(tx.connection())?;
    if !known.iter().any(|machine| machine.id == agent.machine && (machine.connected || machine.asleep)) {
        let text = "The files can only change while the worker's machine is connected.";
        return Err(Error::conflict("machine_offline", text));
    }
    let restore = RestoreFiles { workspace: agent.workspace, saved, keep_as: new.version.to_string() };
    let command = send_command(tx, agent.machine, RESTORE_FILES, serde_json::to_value(restore)?)?;
    agents_versions_store::add_move(tx.connection(), &new, command)?;
    publish(tx, id, "agent.going_back", Some(caller), json!({ "version": new.version }))?;
    Ok(Some(new.version))
}

pub(crate) fn check_not_moving(tx: &Tx<'_>, agent: AgentId) -> Result<()> {
    if agents_versions_store::is_moving(tx.connection(), agent)? {
        let text = "The worker is already going back to another moment.";
        return Err(Error::conflict("going_back", text));
    }
    Ok(())
}

fn saved_files(tx: &Tx<'_>, agent: AgentId, target: Target) -> Result<String> {
    let (name, saved) = match target {
        Target::Before(turn) => {
            let turns = agents_versions_store::turns(tx.connection(), agent)?;
            (turn.to_string(), turns.iter().any(|known| known.id == turn && known.saved))
        }
        Target::Version(id) => {
            let version = agents_versions_store::version(tx.connection(), agent, id)?;
            (id.to_string(), version.is_some_and(|version| version.saved))
        }
    };
    if saved { Ok(name) } else { Err(no_files()) }
}

pub(crate) fn no_files() -> Error {
    Error::conflict("no_saved_files", "The files from that moment were not kept.")
}

pub(crate) fn version_not_found() -> Error {
    Error::not_found("version_not_found", "The conversation has no such version.")
}

/// The machine has changed the files, or could not. False if the command was about something else.
pub(crate) fn files_changed(
    tx: &mut Tx<'_>,
    machine: MachineId,
    command: CommandId,
    event: &RunnerEvent,
) -> Result<bool> {
    let Some(waiting) = agents_versions_store::take_move(tx.connection(), machine, command)? else {
        return Ok(false);
    };
    if event.kind == COMMAND_DONE {
        arrive(tx, &waiting, true, None)?;
        return Ok(true);
    }
    let failure: Failure = event.content()?;
    let data = json!({ "version": waiting.version, "failure": failure });
    publish(tx, waiting.agent, "agent.going_back_failed", None, data)?;
    // It may have reset in the meantime.
    if let Some(limit) = agents_usage_store::limit(tx.connection(), waiting.agent)? {
        agents_usage_flow::save(tx, waiting.agent, &limit)?;
    }
    start_next(tx, waiting.agent)?;
    Ok(true)
}

fn arrive(
    tx: &mut Tx<'_>,
    Move { agent, version, target }: &Move,
    saved: bool,
    by: Option<Caller>,
) -> Result<Option<VersionId>> {
    let agent = *agent;
    let turns = agents_versions_store::turns(tx.connection(), agent)?;
    let visible: BTreeSet<TurnId> = turns.iter().filter(|turn| !turn.hidden).map(|turn| turn.id).collect();
    let (next, returning) = match target {
        Target::Before(turn) => (visible.range(..turn).copied().collect(), Sessions::new()),
        Target::Version(id) => {
            let left =
                agents_versions_store::version(tx.connection(), agent, *id)?.ok_or_else(version_not_found)?;
            // It is the present now, and changes as the work goes on.
            agents_versions_store::remove_version(tx.connection(), *id)?;
            (left.turns, left.sessions)
        }
    };
    let current = agents_harness_store::sessions(tx.connection(), agent)?;
    let switched = switch(&turns, &next, current, returning);
    // Without something of its own, there is nothing to return to.
    let is_kept = saved || !visible.is_subset(&next);
    let left = is_kept.then_some(*version);
    if is_kept {
        let left_at_ms = tx.now().as_millisecond();
        let version =
            SavedVersion { id: *version, turns: visible, sessions: switched.left, saved, left_at_ms };
        agents_versions_store::add_version(tx.connection(), agent, &version)?;
    }
    for (harness, session) in &switched.now {
        agents_harness_store::save_session(tx.connection(), agent, harness, session)?;
    }
    agents_versions_store::show_only(tx.connection(), agent, &next)?;
    // The user chose this moment, and what was new may no longer be in the conversation.
    read_up_to(tx, agent, u64::MAX)?;
    publish(tx, agent, "agent.version_changed", by, json!({ "left": left, "files": saved }))?;
    // What it interrupted is no longer part of the conversation.
    agents_usage_flow::close(tx, agent)?;
    start_next(tx, agent)?;
    Ok(left)
}

fn publish(
    tx: &mut Tx<'_>,
    agent: AgentId,
    kind: &'static str,
    by: Option<Caller>,
    data: Value,
) -> Result<()> {
    tx.publish(NewEvent { topic: format!("agent:{agent}"), kind, actor: by.map(Caller::name), data })
}

use huxflux_kernel::{CommandId, Error, MachineId, Result, TurnId};
use huxflux_machines::{Listener, send_command};
use huxflux_protocol::{
    COMMAND_DONE, COMMAND_FAILED, Failure, Outcome, RUNNING, RunnerEvent, Running, STOP_TURN, StopTurn,
    TURN_ASKED, TURN_ENDED, TURN_ENTRY, TurnAsked, TurnEnded, TurnEntry, TurnStarted,
};
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_flow::{change_turn, deliver, start_next, workspace_changed},
    agents_model::{Question, Turn},
    agents_store,
    agents_turn::Change,
};

/// Handles everything runners report about workspaces and agents.
pub struct AgentsListener;

impl Listener for AgentsListener {
    fn received(&self, tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()> {
        if let Some(workspace) = huxflux_workspaces::react(tx, machine, event)? {
            return workspace_changed(tx, &workspace);
        }
        match (event.kind.as_str(), event.command) {
            (COMMAND_DONE | COMMAND_FAILED, Some(command)) => command_ended(tx, machine, command, event),
            (TURN_ENTRY, _) => add_entry(tx, machine, &event.content()?),
            (TURN_ASKED, _) => asked(tx, machine, event.content()?),
            (TURN_ENDED, _) => ended(tx, machine, event.content()?),
            (RUNNING, _) => compare(tx, machine, &event.content()?),
            _ => Ok(()),
        }
    }
}

fn command_ended(tx: &mut Tx<'_>, machine: MachineId, command: CommandId, event: &RunnerEvent) -> Result<()> {
    let done = event.kind == COMMAND_DONE;
    if let Some(turn) = agents_store::turn_started_by(tx.connection(), machine, command)? {
        if turn.state.has_ended() {
            return Ok(());
        }
        return if done {
            started(tx, &turn, &event.content()?)
        } else {
            change_turn(tx, &turn, Change::Failed, Some(event.content()?))
        };
    }
    if let Some(turn) = agents_store::turn_stopped_by(tx.connection(), machine, command)? {
        // The machine doesn't have this turn, so no end will ever come.
        return if done || turn.state.has_ended() { Ok(()) } else { lost(tx, &turn) };
    }
    if let Some(message) = agents_store::message_sent_by(tx.connection(), machine, command)? {
        if let (true, Some(turn)) = (done, message.turn) {
            return deliver(tx, &message, turn);
        }
        agents_store::return_to_queue(tx.connection(), message.id)?;
        return start_next(tx, message.agent);
    }
    Ok(())
}

fn started(tx: &mut Tx<'_>, turn: &Turn, started: &TurnStarted) -> Result<()> {
    if let Some(session) = &started.session {
        agents_store::save_session(tx.connection(), turn.agent, session)?;
    }
    if let Some(message) = agents_store::message(tx.connection(), turn.message)? {
        deliver(tx, &message, turn.id)?;
    }
    change_turn(tx, turn, Change::Confirmed, None)
}

fn add_entry(tx: &mut Tx<'_>, machine: MachineId, entry: &TurnEntry) -> Result<()> {
    let turn = active(tx, machine, entry.turn)?;
    let content = Some(&entry.content);
    if !agents_store::add_entry(tx.connection(), turn.agent, turn.id, entry.id, &entry.kind, content)? {
        return Err(duplicate());
    }
    tx.publish(NewEvent {
        topic: format!("agent:{}", turn.agent),
        kind: "entry.added",
        actor: None,
        data: serde_json::to_value(entry)?,
    })
}

fn asked(tx: &mut Tx<'_>, machine: MachineId, asked: TurnAsked) -> Result<()> {
    let turn = active(tx, machine, asked.turn)?;
    let question = Question { id: asked.question, turn: turn.id, content: asked.content, answer: None };
    if !agents_store::add_question(tx.connection(), &question)? {
        return Err(duplicate());
    }
    tx.publish(NewEvent {
        topic: format!("agent:{}", turn.agent),
        kind: "question.asked",
        actor: None,
        data: serde_json::to_value(&question)?,
    })?;
    change_turn(tx, &turn, Change::Asked, None)
}

fn ended(tx: &mut Tx<'_>, machine: MachineId, ended: TurnEnded) -> Result<()> {
    let turn = active(tx, machine, ended.turn)?;
    match ended.outcome {
        Outcome::Finished => change_turn(tx, &turn, Change::Finished, None),
        Outcome::Stopped => change_turn(tx, &turn, Change::Stopped, None),
        Outcome::Failed(failure) => change_turn(tx, &turn, Change::Failed, Some(failure)),
    }
}

/// The machine lists what is running. A turn it hasn't confirmed yet may still be on its way there.
fn compare(tx: &mut Tx<'_>, machine: MachineId, running: &Running) -> Result<()> {
    let known = agents_store::active_turns_on(tx.connection(), machine)?;
    for turn in &running.turns {
        if !known.iter().any(|known| known.id == *turn) {
            let stop = serde_json::to_value(StopTurn { turn: *turn })?;
            send_command(tx, machine, STOP_TURN, stop)?;
        }
    }
    for turn in known {
        if turn.confirmed && !running.turns.contains(&turn.id) {
            lost(tx, &turn)?;
        }
    }
    Ok(())
}

fn lost(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    let failure = Failure {
        code: "turn_lost".into(),
        message: "The turn is no longer running on its machine. It may have restarted.".into(),
    };
    change_turn(tx, turn, Change::Failed, Some(failure))
}

fn active(tx: &Tx<'_>, machine: MachineId, id: TurnId) -> Result<Turn> {
    agents_store::turn_on(tx.connection(), machine, id)?
        .filter(|turn| !turn.state.has_ended())
        .ok_or_else(|| Error::conflict("turn_ended", "This turn has ended or is not on this machine."))
}

/// Not a database error, which would make the machine send the event again forever.
fn duplicate() -> Error {
    Error::conflict("duplicate_id", "This ID was used before.")
}

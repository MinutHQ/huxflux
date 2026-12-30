//! Starting, changing and ending turns, and moving messages from the queue into them.

use huxflux_kernel::{AgentId, Error, Result, TurnId};
use huxflux_machines::send_command;
use huxflux_protocol::{Failure, Input, START_TURN, StartTurn};
use huxflux_store::{NewEvent, Tx};
use huxflux_workspaces::{Workspace, WorkspaceState, workspace};

use crate::{
    agents_model::{AgentRecord, Message, MessageState, Turn, agent_not_found},
    agents_store,
    agents_turn::{Change, TurnState, next},
};

/// The only way a turn changes. When it ends, the next message in the queue starts a new one.
pub(crate) fn change_turn(
    tx: &mut Tx<'_>,
    turn: &Turn,
    change: Change,
    failure: Option<Failure>,
) -> Result<()> {
    if apply(tx, turn, change, failure)?.state.has_ended() {
        start_next(tx, turn.agent)?;
    }
    Ok(())
}

/// Starts a turn with the next message in the queue, unless one is active.
pub(crate) fn start_next(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), agent)?.ok_or_else(agent_not_found)?;
    while agents_store::active_turn(tx.connection(), agent.id)?.is_none() {
        let Some(message) = agents_store::next_in_queue(tx.connection(), agent.id)? else {
            return Ok(());
        };
        let turn = Turn {
            id: TurnId::generate(),
            agent: agent.id,
            message: message.id,
            state: TurnState::Queued,
            confirmed: false,
            failure: None,
        };
        save_and_publish(tx, &turn)?;
        agents_store::send_into(tx.connection(), message.id, turn.id, None)?;
        send_when_ready(tx, &agent, &turn)?;
    }
    Ok(())
}

/// Sends a queued turn to the machine, or ends it if its workspace will never be ready.
fn send_when_ready(tx: &mut Tx<'_>, agent: &AgentRecord, turn: &Turn) -> Result<()> {
    let Workspace { state, folder, failure, .. } = workspace(tx.connection(), agent.workspace)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "The agent's workspace is missing."))?;
    let folder = match (state, folder) {
        (WorkspaceState::Ready, Some(folder)) => folder,
        (WorkspaceState::Preparing | WorkspaceState::Removing, _) => return Ok(()),
        _ => {
            let failure = failure.unwrap_or_else(|| Failure {
                code: "no_workspace".into(),
                message: "The agent has no workspace.".into(),
            });
            return apply(tx, turn, Change::Failed, Some(failure)).map(drop);
        }
    };
    let message = agents_store::message(tx.connection(), turn.message)?
        .ok_or_else(|| Error::not_found("message_not_found", "The turn's message is missing."))?;
    let start = StartTurn {
        turn: turn.id,
        agent: agent.id,
        harness: agent.harness.clone(),
        folder,
        session: agent.session.clone(),
        settings: agent.settings.clone(),
        message: Input { id: message.id, text: message.text },
    };
    let command = send_command(tx, agent.machine, START_TURN, serde_json::to_value(start)?)?;
    agents_store::set_start_command(tx.connection(), turn.id, command)?;
    apply(tx, turn, Change::Sent, None).map(drop)
}

pub(crate) fn workspace_changed(tx: &mut Tx<'_>, workspace: &Workspace) -> Result<()> {
    let Some(agent) = agents_store::agent_in(tx.connection(), workspace.id)? else {
        return Ok(());
    };
    if let Some(turn) = agents_store::active_turn(tx.connection(), agent.id)?
        && turn.state == TurnState::Queued
    {
        send_when_ready(tx, &agent, &turn)?;
    }
    start_next(tx, agent.id)
}

/// The agent has received the message, so it becomes part of the transcript.
pub(crate) fn deliver(tx: &mut Tx<'_>, message: &Message, turn: TurnId) -> Result<()> {
    if message.state != MessageState::Waiting {
        return Ok(());
    }
    agents_store::add_entry(tx.connection(), message.agent, turn, message.id, "message", None)?;
    set_message_state(tx, message, MessageState::Delivered)
}

pub(crate) fn set_message_state(tx: &mut Tx<'_>, message: &Message, state: MessageState) -> Result<()> {
    agents_store::save_message_state(tx.connection(), message.id, state)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", message.agent),
        kind: "message.changed",
        actor: None,
        data: serde_json::json!({ "id": message.id, "state": state }),
    })
}

fn apply(tx: &mut Tx<'_>, turn: &Turn, change: Change, failure: Option<Failure>) -> Result<Turn> {
    let Some(state) = next(turn.state, change) else {
        let text = format!("A turn that is {} can't change like this.", turn.state.as_str());
        let code = if turn.state.has_ended() { "turn_ended" } else { "unexpected_change" };
        return Err(Error::conflict(code, text));
    };
    let confirmed = turn.confirmed || change == Change::Confirmed;
    let failure = failure.filter(|_| state == TurnState::Failed);
    let changed = state != turn.state;
    let turn = Turn { state, confirmed, failure, ..turn.clone() };
    agents_store::save_turn(tx.connection(), &turn)?;
    if changed {
        publish(tx, &turn)?;
    }
    if state.has_ended() {
        settle_messages(tx, &turn)?;
    }
    Ok(turn)
}

/// The message that started the turn is not tried again, or a failure would repeat forever.
fn settle_messages(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    for message in agents_store::undelivered_in(tx.connection(), turn.id)? {
        if message.id != turn.message {
            agents_store::return_to_queue(tx.connection(), message.id)?;
        } else if turn.state == TurnState::Stopped {
            set_message_state(tx, &message, MessageState::Cancelled)?;
        } else {
            set_message_state(tx, &message, MessageState::Failed)?;
        }
    }
    Ok(())
}

fn save_and_publish(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    agents_store::save_turn(tx.connection(), turn)?;
    publish(tx, turn)
}

fn publish(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    tx.publish(NewEvent {
        topic: format!("agent:{}", turn.agent),
        kind: "turn.changed",
        actor: None,
        data: serde_json::json!({ "id": turn.id, "state": turn.state, "failure": turn.failure }),
    })
}

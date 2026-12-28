use huxflux_kernel::{AgentId, EntryId, Error, Result};
use huxflux_machines::send_command;
use huxflux_policy::Caller;
use huxflux_protocol::{Input, SEND_INPUT, SendInput};
use huxflux_store::{NewEvent, Tx};
use huxflux_workspaces::{WorkspaceState, workspace};

use crate::{
    agents_flow::start_next,
    agents_model::{
        AgentRecord, Delivery, Message, MessageState, NewMessage, agent_not_found, check_can_message,
        check_text,
    },
    agents_store,
    agents_turn::TurnState,
};

/// Saved before it is accepted, so a restart can't lose it.
pub fn send_message(tx: &mut Tx<'_>, caller: Caller, to: AgentId, new: NewMessage) -> Result<EntryId> {
    let agent = agents_store::agent(tx.connection(), to)?.ok_or_else(agent_not_found)?;
    let author = match caller {
        Caller::User => None,
        Caller::Agent(subject) => Some(subject.agent),
    };
    let sender = author.map(|id| agents_store::agent(tx.connection(), id)).transpose()?.flatten();
    check_can_message(caller, &agent, sender.and_then(|sender| sender.started_by))?;
    check_text(&new.text)?;
    if let Some(key) = &new.key
        && let Some(sent) = agents_store::message_with_key(tx.connection(), to, key)?
    {
        return if sent.text == new.text && sent.author == author {
            Ok(sent.id)
        } else {
            Err(Error::conflict("key_reused", "Another message was sent with this key."))
        };
    }
    check_workspace(tx, &agent)?;

    let message = Message {
        id: EntryId::generate(),
        agent: to,
        author,
        text: new.text,
        state: MessageState::Waiting,
        sent_at_ms: tx.now().as_millisecond(),
        turn: None,
    };
    agents_store::add_message(tx.connection(), &message, new.key.as_deref())?;
    tx.publish(NewEvent {
        topic: format!("agent:{to}"),
        kind: "message.sent",
        actor: Some(caller.name()),
        data: serde_json::to_value(&message)?,
    })?;
    if new.delivery == Delivery::ThisTurn {
        send_into_turn(tx, &agent, &message)?;
    }
    start_next(tx, to)?;
    Ok(message.id)
}

fn send_into_turn(tx: &mut Tx<'_>, agent: &AgentRecord, message: &Message) -> Result<()> {
    let Some(turn) = agents_store::active_turn(tx.connection(), agent.id)? else {
        return Ok(());
    };
    if matches!(turn.state, TurnState::Queued | TurnState::Stopping) {
        return Ok(());
    }
    let input = SendInput { turn: turn.id, message: Input { id: message.id, text: message.text.clone() } };
    let command = send_command(tx, agent.machine, SEND_INPUT, serde_json::to_value(input)?)?;
    agents_store::send_into(tx.connection(), message.id, turn.id, Some(command))
}

fn check_workspace(tx: &Tx<'_>, agent: &AgentRecord) -> Result<()> {
    let state = workspace(tx.connection(), agent.workspace)?.map(|workspace| workspace.state);
    match state {
        Some(WorkspaceState::Preparing | WorkspaceState::Ready) => Ok(()),
        _ => Err(Error::conflict("no_workspace", "The agent has no workspace to work in.")),
    }
}

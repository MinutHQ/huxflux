use huxflux_kernel::{AgentId, EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_flow::add_message,
    agents_model::{Message, MessageState, NewMessage, agent_not_found, check_can_message, check_text},
    agents_queries::has_workspace,
    agents_store,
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
    if !has_workspace(tx.connection(), &agent)? {
        return Err(Error::conflict("no_workspace", "The agent has no workspace to work in."));
    }

    let message = Message {
        id: EntryId::generate(),
        agent: to,
        author,
        approval: None,
        text: new.text,
        state: MessageState::Waiting,
        sent_at_ms: tx.now().as_millisecond(),
        turn: None,
    };
    add_message(tx, &agent, &message, Some(caller.name()), new.delivery, new.key.as_deref())?;
    Ok(message.id)
}

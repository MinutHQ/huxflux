use huxflux_kernel::{AgentId, EntryId, Result};
use huxflux_protocol::Author;
use huxflux_store::Tx;

use crate::{
    agents_flow::add_message,
    agents_model::{Delivery, Message, MessageState, agent_not_found},
    agents_queries::is_active,
    agents_store,
};

/// Passes on news from the hub, which never counts as the user's own words, once the current turn has ended.
/// `about` names the topic it is from. Returns nothing if the agent can't do anything anymore.
pub fn tell_agent(tx: &mut Tx<'_>, agent: AgentId, about: String, text: String) -> Result<Option<EntryId>> {
    if !is_active(tx.connection(), agent)? {
        return Ok(None);
    }
    let agent = agents_store::agent(tx.connection(), agent)?.ok_or_else(agent_not_found)?;
    let message = Message {
        id: EntryId::generate(),
        agent: agent.id,
        author: Author::Huxflux {},
        tags: Vec::new(),
        held: false,
        approval: None,
        about: Some(about),
        text,
        reply_to: None,
        command: false,
        files: Vec::new(),
        state: MessageState::Waiting,
        sent_at_ms: tx.now().as_millisecond(),
        turn: None,
    };
    add_message(tx, &agent, &message, None, Delivery::NextTurn, None)?;
    Ok(Some(message.id))
}

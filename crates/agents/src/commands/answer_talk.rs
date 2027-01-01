use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_events::AgentEvent,
    agents_flow::set_message_state,
    agents_model::MessageState,
    agents_store,
    agents_tags_flow::work_finished,
    agents_tags_store::{finish_to_bot, held},
};

/// The user lets a bot and the worker go on, or ends their talk. Then the message that waited is dropped, and the next
/// one waits again.
pub fn answer_talk(tx: &mut Tx<'_>, caller: Caller, agent: AgentId, go_on: bool) -> Result<()> {
    caller.require_user()?;
    let waiting = held(tx.connection(), Some(agent))?;
    if waiting.is_empty() {
        return Ok(());
    }
    if go_on {
        return work_finished(tx, agent);
    }
    for one in waiting {
        if one.by_worker {
            finish_to_bot(tx.connection(), one.entry, one.bot)?;
        } else if let Some(message) = agents_store::message(tx.connection(), one.entry)? {
            set_message_state(tx, &message, MessageState::Cancelled)?;
        }
    }
    let ended = AgentEvent::TalkEnded {};
    tx.publish(NewEvent::new(format!("agent:{agent}"), Some(caller.name()), &ended)?)
}

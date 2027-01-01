use huxflux_kernel::{EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{agents_flow::set_message_state, agents_model::MessageState, agents_store};

/// Takes a message out of the queue. Everyone but the user can take back only their own.
pub fn cancel_message(tx: &mut Tx<'_>, caller: Caller, id: EntryId) -> Result<()> {
    let message = agents_store::message(tx.connection(), id)?
        .filter(|message| match caller {
            Caller::User => true,
            Caller::Agent(subject) => message.author.worker() == Some(subject.agent),
            Caller::Outside(id) => message.author.bot().is_some_and(|bot| bot.id == id),
        })
        .ok_or_else(|| Error::not_found("message_not_found", "There is no such message."))?;
    match (message.state, message.turn) {
        (MessageState::Cancelled, _) => Ok(()),
        (MessageState::Waiting, None) => set_message_state(tx, &message, MessageState::Cancelled),
        _ => Err(Error::conflict("already_sent", "The message is already on its way to the agent.")),
    }
}

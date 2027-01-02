use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::{Tx, next_seq};

use crate::{
    agents_reading_flow::{marks, publish_reading},
    agents_reading_store,
};

/// Reminds the user of a chat. How far it was read stays the same.
pub fn mark_unread(tx: &mut Tx<'_>, caller: Caller, id: AgentId) -> Result<()> {
    caller.require_user()?;
    let marks = marks(tx.connection(), id)?;
    if marks.marked_unread > marks.read_to {
        return Ok(());
    }
    // A device that read the chat before this can still say so later. That must not undo it.
    let seq = next_seq(tx.connection())?;
    agents_reading_store::save_marked_unread(tx.connection(), id, seq)?;
    publish_reading(tx, id, caller)
}

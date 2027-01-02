use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_archiving::{Archiving, archiving},
    agents_archiving_store::save_archiving,
    agents_events::AgentEvent,
};

/// Counts from now on. Nothing happens to chats that were merged or archived before.
pub fn set_archiving(tx: &mut Tx<'_>, caller: Caller, new: Archiving) -> Result<()> {
    caller.require_user()?;
    if archiving(tx.connection())? == new {
        return Ok(());
    }
    save_archiving(tx.connection(), new)?;
    tx.publish(NewEvent::new("archiving", Some(caller.name()), &AgentEvent::ArchivingChanged(new))?)
}

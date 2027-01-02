use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_archiving::{Archiving, ArchivingChange, archiving},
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

/// Leaves alone what isn't named, so that two apps don't undo each other's choice.
pub fn change_archiving(tx: &mut Tx<'_>, caller: Caller, change: ArchivingChange) -> Result<()> {
    let now = archiving(tx.connection())?;
    let new = Archiving {
        archive_merged: change.archive_merged.unwrap_or(now.archive_merged),
        stop_programs: change.stop_programs.unwrap_or(now.stop_programs),
    };
    set_archiving(tx, caller, new)
}

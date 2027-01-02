use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_events::WorkspaceEvent,
    workspaces_source_control::SourceControl,
    workspaces_source_control_store::{save_source_control, source_control},
};

/// Applies from the next workspace and the next update.
pub fn set_source_control(tx: &mut Tx<'_>, caller: Caller, new: SourceControl) -> Result<()> {
    caller.require_user()?;
    if source_control(tx.connection())? == new {
        return Ok(());
    }
    save_source_control(tx.connection(), &new)?;
    let event = WorkspaceEvent::SourceControlChanged(new);
    tx.publish(NewEvent::new("source-control", Some(caller.name()), &event)?)
}

use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_policy::Caller;
use huxflux_protocol::{READ_CHANGES, ReadChanges};
use huxflux_store::Tx;

use crate::{workspaces_model::WorkspaceState, workspaces_store};

/// Asks the machine for the whole list. It arrives as a `workspace.changes` event, also if nothing is new.
pub fn read_changes(tx: &mut Tx<'_>, caller: Caller, id: WorkspaceId) -> Result<()> {
    caller.require_user()?;
    let workspace = workspaces_store::workspace(tx.connection(), id)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))?;
    if workspace.state != WorkspaceState::Ready {
        return Err(Error::conflict("workspace_not_ready", "The workspace is not ready."));
    }
    let content = serde_json::to_value(ReadChanges { workspace: id })?;
    send_command(tx, workspace.machine, READ_CHANGES, content).map(drop)
}

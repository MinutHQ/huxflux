use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_policy::Caller;
use huxflux_protocol::{REMOVE_WORKSPACE, RemoveWorkspace};
use huxflux_store::Tx;

use crate::{
    workspaces_model::{Workspace, WorkspaceState},
    workspaces_reactions::save_and_publish,
    workspaces_store,
};

/// Refused by the runner if changes would be lost, unless the user chose to discard them.
pub fn remove_workspace(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: WorkspaceId,
    discard_changes: bool,
) -> Result<()> {
    caller.require_user()?;
    let workspace = workspaces_store::workspace(tx.connection(), id)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))?;
    if matches!(workspace.state, WorkspaceState::Removing | WorkspaceState::Removed) {
        return Ok(());
    }
    if workspace.state == WorkspaceState::Planned {
        // There is nothing on the machine yet.
        return save_and_publish(tx, &Workspace { state: WorkspaceState::Removed, ..workspace }, None);
    }
    let remove = RemoveWorkspace { workspace: id, discard_changes };
    let command = send_command(tx, workspace.machine, REMOVE_WORKSPACE, serde_json::to_value(remove)?)?;
    let workspace = Workspace { state: WorkspaceState::Removing, failure: None, ..workspace };
    save_and_publish(tx, &workspace, Some(command))
}

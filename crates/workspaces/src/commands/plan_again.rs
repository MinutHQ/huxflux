use huxflux_kernel::{Error, MachineId, Result, WorkspaceId};
use huxflux_store::Tx;

use crate::{
    workspaces_earlier_store,
    workspaces_model::{Workspace, WorkspaceState},
    workspaces_reactions::save_and_publish,
    workspaces_saved_store, workspaces_setup_store, workspaces_store,
};

/// For a workspace whose place is gone. It starts from the saved work, or else from its line. `line` is for work that has
/// none. Returns whether there is saved work. The caller must already have asked `policy`.
pub fn plan_again(tx: &mut Tx<'_>, id: WorkspaceId, machine: MachineId, line: &str) -> Result<bool> {
    let known = workspaces_store::workspace(tx.connection(), id)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))?;
    let from = known.line.clone();
    let wanted = known.repository.map(|_| from.clone().unwrap_or_else(|| line.to_owned()));
    let planned = Workspace {
        machine,
        line: wanted,
        operation: None,
        used_folder: None,
        state: WorkspaceState::Planned,
        folder: None,
        failure: None,
        ..known
    };
    workspaces_earlier_store::save_place(tx.connection(), &planned)?;
    workspaces_earlier_store::save_from(tx.connection(), id, from.as_deref())?;
    workspaces_setup_store::forget(tx.connection(), id)?;
    workspaces_store::forget_changes(tx.connection(), id)?;
    save_and_publish(tx, &planned, None)?;
    Ok(workspaces_saved_store::moment(tx.connection(), id)?.is_some())
}

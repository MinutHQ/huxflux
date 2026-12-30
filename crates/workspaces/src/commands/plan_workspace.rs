use huxflux_kernel::{MachineId, Result, WorkspaceId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    workspaces_earlier_store,
    workspaces_model::{EarlierWork, Workspace, WorkspaceState},
    workspaces_reactions::save_and_publish,
    workspaces_store,
};

/// For work that began elsewhere and may never go on. Nothing happens on the machine until `begin_workspace`.
pub fn plan_workspace(
    tx: &mut Tx<'_>,
    caller: Caller,
    machine: MachineId,
    work: EarlierWork,
) -> Result<WorkspaceId> {
    caller.require_user()?;
    let EarlierWork { repository, base, from, line } = work;
    let line = match (repository, line) {
        (Some(repository), Some(line)) => {
            Some(workspaces_store::free_line(tx.connection(), repository, &line)?)
        }
        _ => None,
    };
    let workspace = Workspace {
        id: WorkspaceId::generate(),
        machine,
        repository,
        line,
        operation: None,
        base,
        used_folder: None,
        state: WorkspaceState::Planned,
        folder: None,
        failure: None,
    };
    save_and_publish(tx, &workspace, None)?;
    workspaces_earlier_store::save_from(tx.connection(), workspace.id, from.as_deref())?;
    Ok(workspace.id)
}

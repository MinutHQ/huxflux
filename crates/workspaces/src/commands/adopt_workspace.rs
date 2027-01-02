use huxflux_kernel::{MachineId, RepositoryId, Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_policy::Caller;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, RepositorySource};
use huxflux_store::Tx;

use crate::{
    commands::create_workspace::check_unused,
    workspaces_model::{Workspace, WorkspaceState, check_folder},
    workspaces_reactions::save_and_publish,
};

/// Goes on in a folder that already has work, such as a worktree of an earlier version of this program. It is the
/// user's, so nothing in it is ever removed. The work is compared with `base`.
pub fn adopt_workspace(
    tx: &mut Tx<'_>,
    caller: Caller,
    machine: MachineId,
    repository: RepositoryId,
    folder: &str,
    base: Option<String>,
) -> Result<WorkspaceId> {
    caller.require_user()?;
    let folder = check_folder(folder)?.to_owned();
    check_unused(tx, machine, &folder)?;
    let id = WorkspaceId::generate();
    let prepare = PrepareWorkspace {
        workspace: id,
        repository: Some(RepositorySource {
            id: repository,
            url: None,
            folder: Some(folder.clone()),
            without_fetch: false,
        }),
        line: None,
        base: base.clone(),
        from: None,
        direct: true,
        copy: None,
        restore: None,
    };
    let command = send_command(tx, machine, PREPARE_WORKSPACE, serde_json::to_value(prepare)?)?;
    let workspace = Workspace {
        id,
        machine,
        repository: Some(repository),
        line: None,
        operation: None,
        base,
        used_folder: Some(folder),
        state: WorkspaceState::Preparing,
        folder: None,
        failure: None,
    };
    save_and_publish(tx, &workspace, Some(command))?;
    Ok(id)
}

use huxflux_kernel::{Error, MachineId, Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, RepositorySource};
use huxflux_store::Tx;

use crate::{
    workspaces_model::{NewWorkspace, Workspace, WorkspaceState},
    workspaces_reactions::save_and_publish,
    workspaces_store,
};

/// Part of starting an agent, so the caller must already have asked `policy` about that.
pub fn create_workspace(tx: &mut Tx<'_>, machine: MachineId, new: NewWorkspace) -> Result<WorkspaceId> {
    let NewWorkspace { repository, line, base } = new;
    let source = match repository {
        None => None,
        Some(id) => {
            let known = workspaces_store::repository_by_id(tx.connection(), id)?
                .ok_or_else(|| Error::not_found("repository_not_found", "There is no such repository."))?;
            let folder = workspaces_store::folder(tx.connection(), id, machine)?;
            if known.url.is_none() && folder.is_none() {
                let text = "This repository has no address and no folder on this machine.";
                return Err(Error::conflict("repository_not_on_machine", text));
            }
            Some(RepositorySource { id, url: known.url, folder })
        }
    };
    if let (Some(repository), Some(line)) = (repository, &line)
        && workspaces_store::line_is_used(tx.connection(), repository, line)?
    {
        return Err(Error::conflict("line_in_use", format!("Another workspace is already on {line}.")));
    }
    let id = WorkspaceId::generate();
    let prepare =
        PrepareWorkspace { workspace: id, repository: source, line: line.clone(), base: base.clone() };
    let command = send_command(tx, machine, PREPARE_WORKSPACE, serde_json::to_value(prepare)?)?;
    let workspace = Workspace {
        id,
        machine,
        repository,
        line,
        base,
        state: WorkspaceState::Preparing,
        folder: None,
        failure: None,
    };
    save_and_publish(tx, &workspace, Some(command))?;
    Ok(id)
}

use huxflux_kernel::{Error, MachineId, RepositoryId, Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, RepositorySource};
use huxflux_store::Tx;
use rusqlite::Connection;

use crate::{
    workspaces_lines_store,
    workspaces_model::{NewWorkspace, Workspace, WorkspaceState},
    workspaces_queries,
    workspaces_reactions::save_and_publish,
    workspaces_repositories_store::is_removed,
    workspaces_store,
};

/// Part of starting an agent, so the caller must already have asked `policy` about that.
pub fn create_workspace(tx: &mut Tx<'_>, machine: MachineId, new: NewWorkspace) -> Result<WorkspaceId> {
    let NewWorkspace { repository, line, base, project, direct, copy } = new;
    if direct && (repository.is_none() || line.is_some() || base.is_some()) {
        let text =
            "Working directly in a folder needs a repository, and uses the version that is open there.";
        return Err(Error::invalid("invalid_direct", text));
    }
    if let Some(id) = repository
        && is_removed(tx.connection(), id)?
    {
        let text = "This repository was removed. Add it again first.";
        return Err(Error::conflict("repository_removed", text));
    }
    let own = match (project, repository) {
        (Some(project), Some(repository)) if !direct => {
            workspaces_lines_store::line(tx.connection(), project, repository)?
        }
        _ => None,
    };
    let base = match own {
        Some(own) => {
            own.check_machine(machine)?;
            base.or_else(|| own.machine.map(|_| own.line))
        }
        None => base,
    };
    // A copy starts like the other workspace, and work in the user's folder from what is open there.
    let base = match repository.filter(|_| base.is_none() && copy.is_none() && !direct) {
        Some(id) => workspaces_queries::repository(tx.connection(), id)?.base,
        None => base,
    };
    let source = repository.map(|id| source(tx.connection(), machine, id)).transpose()?;
    let used_folder = if direct { Some(folder_to_use(tx, machine, source.as_ref())?) } else { None };
    let line = match (repository, line) {
        (Some(repository), Some(line)) => {
            Some(workspaces_store::free_line(tx.connection(), repository, &line)?)
        }
        (_, line) => line,
    };
    let id = WorkspaceId::generate();
    let prepare = PrepareWorkspace {
        workspace: id,
        repository: source,
        line: line.clone(),
        base: base.clone(),
        from: None,
        direct,
        copy,
        restore: None,
    };
    let command = send_command(tx, machine, PREPARE_WORKSPACE, serde_json::to_value(prepare)?)?;
    let workspace = Workspace {
        id,
        machine,
        repository,
        line,
        operation: None,
        base,
        used_folder,
        state: WorkspaceState::Preparing,
        folder: None,
        failure: None,
    };
    save_and_publish(tx, &workspace, Some(command))?;
    Ok(id)
}

/// Where the machine finds the repository.
pub fn source(connection: &Connection, machine: MachineId, id: RepositoryId) -> Result<RepositorySource> {
    let known = workspaces_queries::repository(connection, id)?;
    let folder = known.folders.into_iter().find(|one| one.machine == machine).map(|one| one.folder);
    if known.url.is_none() && folder.is_none() {
        let text = "This repository has no address and no folder on this machine.";
        return Err(Error::conflict("repository_not_on_machine", text));
    }
    let without_fetch = !workspaces_queries::source_control(connection)?.fetch_first;
    Ok(RepositorySource { id, url: known.url, folder, without_fetch })
}

fn folder_to_use(tx: &Tx<'_>, machine: MachineId, source: Option<&RepositorySource>) -> Result<String> {
    let folder = source.and_then(|source| source.folder.clone()).ok_or_else(|| {
        Error::conflict("no_folder_on_machine", "This repository has no folder on this machine to work in.")
    })?;
    check_unused(tx, machine, &folder)?;
    Ok(folder)
}

pub(crate) fn check_unused(tx: &Tx<'_>, machine: MachineId, folder: &str) -> Result<()> {
    if !workspaces_store::folder_is_used(tx.connection(), machine, folder)? {
        return Ok(());
    }
    let text =
        "Another worker already works in this folder. Remove it first, or start this one on its own branch.";
    Err(Error::conflict("folder_in_use", text))
}

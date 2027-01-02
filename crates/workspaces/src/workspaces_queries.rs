use std::collections::BTreeMap;

use huxflux_kernel::{MachineId, ProjectId, RepositoryId, Result, WorkspaceId};
use rusqlite::Connection;

use crate::{
    workspaces_addresses::same_address,
    workspaces_changes::ChangedFiles,
    workspaces_earlier_store, workspaces_lines_store,
    workspaces_merges::Merge,
    workspaces_model::{
        Place, ProjectLine, Repository, Work, Workspace, check_folder, check_url, repository_not_found,
    },
    workspaces_repositories_store, workspaces_saved_store,
    workspaces_setup::{Setup, SetupScript, SetupState},
    workspaces_setup_store,
    workspaces_source_control::SourceControl,
    workspaces_source_control_store, workspaces_store,
};

pub fn source_control(connection: &Connection) -> Result<SourceControl> {
    workspaces_source_control_store::source_control(connection)
}

pub fn repositories(connection: &Connection) -> Result<Vec<Repository>> {
    workspaces_repositories_store::repositories(connection)
}

pub fn repository(connection: &Connection, id: RepositoryId) -> Result<Repository> {
    workspaces_repositories_store::repository_by_id(connection, id)?.ok_or_else(repository_not_found)
}

/// What every workspace is for, or this one. Also those that were removed.
pub fn places(connection: &Connection, of: Option<WorkspaceId>) -> Result<BTreeMap<WorkspaceId, Place>> {
    workspaces_store::places(connection, of)
}

/// Whether a worker is in this folder of the user.
pub fn folder_is_used(connection: &Connection, machine: MachineId, folder: &str) -> Result<bool> {
    workspaces_store::folder_is_used(connection, machine, check_folder(folder)?)
}

pub fn repository_in(
    connection: &Connection,
    machine: MachineId,
    folder: &str,
) -> Result<Option<RepositoryId>> {
    workspaces_earlier_store::repository_in(connection, machine, check_folder(folder)?)
}

/// The one that a clone on a machine belongs to. Its address can be written in another way here.
pub fn repository_like(
    connection: &Connection,
    url: Option<&str>,
    (machine, folder): (MachineId, &str),
) -> Result<Option<RepositoryId>> {
    if let Some(known) = repository_in(connection, machine, folder)? {
        return Ok(Some(known));
    }
    let Some(url) = url.filter(|url| is_address(url)) else { return Ok(None) };
    let all = repositories(connection)?;
    let is_same = |one: &&Repository| one.url.as_deref().is_some_and(|known| same_address(known, url));
    Ok(all.iter().find(is_same).map(|one| one.id))
}

/// Whether a repository can be added with it, from any machine.
pub fn is_address(url: &str) -> bool {
    check_url(url).is_ok()
}

/// Without those that were removed.
pub fn workspaces(connection: &Connection) -> Result<Vec<Workspace>> {
    workspaces_store::workspaces(connection)
}

/// Those with a folder on this machine that can hold work.
pub fn workspaces_on(connection: &Connection, machine: MachineId) -> Result<Vec<Workspace>> {
    let all = workspaces_store::workspaces(connection)?;
    Ok(all.into_iter().filter(|one| one.machine == machine && one.folder.is_some()).collect())
}

pub fn workspace(connection: &Connection, id: WorkspaceId) -> Result<Option<Workspace>> {
    workspaces_store::workspace(connection, id)
}

/// Those that an app shows now.
pub fn shown_workspaces(connection: &Connection) -> Result<Vec<WorkspaceId>> {
    workspaces_store::shown(connection)
}

/// Also known after the workspace was removed.
pub fn work_in(connection: &Connection, id: WorkspaceId) -> Result<Work> {
    let lines = workspaces_store::lines(connection, id)?;
    let published = workspaces_store::published(connection, id)?;
    Ok(Work { lines, published, saved: workspaces_saved_store::saved(connection, id, false)? })
}

/// As last reported. Empty and without `read_at_ms` if nobody looked at it yet.
pub fn changed_files(connection: &Connection, id: WorkspaceId) -> Result<ChangedFiles> {
    Ok(ChangedFiles {
        files: workspaces_store::changes(connection, id)?,
        reading: workspaces_store::reading(connection, id)?,
    })
}

/// Newest first.
pub fn project_lines(connection: &Connection, project: ProjectId) -> Result<Vec<ProjectLine>> {
    workspaces_lines_store::lines(connection, project)
}

pub fn project_line(
    connection: &Connection,
    project: ProjectId,
    repository: RepositoryId,
) -> Result<Option<ProjectLine>> {
    workspaces_lines_store::line(connection, project, repository)
}

pub fn merges(connection: &Connection, id: WorkspaceId) -> Result<Vec<Merge>> {
    workspaces_store::merges(connection, id)
}

pub fn setup_script(connection: &Connection, repository: RepositoryId) -> Result<Option<SetupScript>> {
    workspaces_setup_store::script(connection, repository)
}

pub fn run_script(connection: &Connection, repository: RepositoryId) -> Result<Option<String>> {
    workspaces_repositories_store::run_script(connection, repository)
}

/// What starts the program in this workspace.
pub fn run_script_in(connection: &Connection, id: WorkspaceId) -> Result<Option<String>> {
    let repository = workspaces_store::workspace(connection, id)?.and_then(|known| known.repository);
    Ok(repository.map(|repository| run_script(connection, repository)).transpose()?.flatten())
}

/// `None` if no script ran there.
pub fn setup(connection: &Connection, id: WorkspaceId) -> Result<Option<Setup>> {
    workspaces_setup_store::setup(connection, id)
}

/// Whether messages for the agent in it have to wait.
pub fn waits_for_setup(connection: &Connection, id: WorkspaceId) -> Result<bool> {
    let setup = workspaces_setup_store::setup(connection, id)?;
    Ok(setup.is_some_and(|setup| setup.wait && setup.state == SetupState::Running))
}

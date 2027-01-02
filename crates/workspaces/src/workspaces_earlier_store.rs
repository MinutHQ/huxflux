//! For work that began elsewhere.

use huxflux_kernel::{MachineId, RepositoryId, Result, WorkspaceId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    workspaces_model::Workspace,
    workspaces_store::{parsed, required},
};

/// The repository that has this folder on the machine.
pub(crate) fn repository_in(
    connection: &Connection,
    machine: MachineId,
    folder: &str,
) -> Result<Option<RepositoryId>> {
    let sql = "SELECT repository FROM workspaces_repository_folders f JOIN workspaces_repositories r ON r.id = f.repository
               WHERE f.machine = ?1 AND f.folder = ?2 AND r.removed = 0";
    with_folder(connection, sql, machine, folder)
}

/// Also one that was removed, if none is there.
pub(crate) fn any_with_folder(
    connection: &Connection,
    machine: MachineId,
    folder: &str,
) -> Result<Option<RepositoryId>> {
    let sql = "SELECT repository FROM workspaces_repository_folders f JOIN workspaces_repositories r ON r.id = f.repository
               WHERE f.machine = ?1 AND f.folder = ?2 ORDER BY r.removed, f.repository DESC LIMIT 1";
    with_folder(connection, sql, machine, folder)
}

fn with_folder(
    connection: &Connection,
    sql: &str,
    machine: MachineId,
    folder: &str,
) -> Result<Option<RepositoryId>> {
    let found = connection
        .prepare_cached(sql)?
        .query_row([&machine.to_string(), folder], |row| required(parsed(row, "repository")?, "repository"));
    Ok(found.optional()?)
}

/// The line that has the work of a planned workspace so far.
pub(crate) fn save_from(connection: &Connection, id: WorkspaceId, from: Option<&str>) -> Result<()> {
    connection
        .execute("UPDATE workspaces SET from_line = ?2 WHERE id = ?1", params![id.to_string(), from])?;
    Ok(())
}

pub(crate) fn from(connection: &Connection, id: WorkspaceId) -> Result<Option<String>> {
    let sql = "SELECT from_line FROM workspaces WHERE id = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], |row| row.get(0))?)
}

/// What stays the same for as long as a workspace is in one place.
pub(crate) fn save_place(connection: &Connection, workspace: &Workspace) -> Result<()> {
    let Workspace { id, machine, line, used_folder, .. } = workspace;
    let sql =
        "UPDATE workspaces SET machine = ?2, line = ?3, operation = NULL, used_folder = ?4 WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), machine.to_string(), line, used_folder])?;
    Ok(())
}

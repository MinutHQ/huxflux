//! For work that began elsewhere.

use huxflux_kernel::{MachineId, RepositoryId, Result, WorkspaceId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::workspaces_store::{parsed, required};

/// The repository that has this folder on the machine.
pub(crate) fn repository_in(
    connection: &Connection,
    machine: MachineId,
    folder: &str,
) -> Result<Option<RepositoryId>> {
    let sql = "SELECT repository FROM workspaces_repository_folders WHERE machine = ?1 AND folder = ?2";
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

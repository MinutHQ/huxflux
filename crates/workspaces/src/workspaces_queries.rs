use huxflux_kernel::{Result, WorkspaceId};
use rusqlite::Connection;

use crate::{
    workspaces_changes::ChangedFiles,
    workspaces_merges::Merge,
    workspaces_model::{Repository, Work, Workspace},
    workspaces_store,
};

pub fn repositories(connection: &Connection) -> Result<Vec<Repository>> {
    workspaces_store::repositories(connection)
}

/// Without those that were removed.
pub fn workspaces(connection: &Connection) -> Result<Vec<Workspace>> {
    workspaces_store::workspaces(connection)
}

pub fn workspace(connection: &Connection, id: WorkspaceId) -> Result<Option<Workspace>> {
    workspaces_store::workspace(connection, id)
}

/// Also known after the workspace was removed.
pub fn work_in(connection: &Connection, id: WorkspaceId) -> Result<Work> {
    let lines = workspaces_store::lines(connection, id)?;
    Ok(Work { lines, published: workspaces_store::published(connection, id)? })
}

/// As last reported. Empty and without `read_at_ms` if nobody looked at it yet.
pub fn changed_files(connection: &Connection, id: WorkspaceId) -> Result<ChangedFiles> {
    Ok(ChangedFiles {
        files: workspaces_store::changes(connection, id)?,
        reading: workspaces_store::reading(connection, id)?,
    })
}

/// Newest first.
pub fn merges(connection: &Connection, id: WorkspaceId) -> Result<Vec<Merge>> {
    workspaces_store::merges(connection, id)
}

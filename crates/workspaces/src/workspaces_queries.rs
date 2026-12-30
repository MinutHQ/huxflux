use huxflux_kernel::{Result, WorkspaceId};
use rusqlite::Connection;

use crate::{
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

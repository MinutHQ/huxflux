use huxflux_kernel::{Result, WorkspaceId};
use rusqlite::Connection;

use crate::{
    workspaces_model::{Repository, Workspace},
    workspaces_store,
};

pub fn repositories(connection: &Connection) -> Result<Vec<Repository>> {
    workspaces_store::repositories(connection)
}

pub fn workspace(connection: &Connection, id: WorkspaceId) -> Result<Option<Workspace>> {
    workspaces_store::workspace(connection, id)
}

use huxflux_kernel::{Result, WorkspaceId};
use rusqlite::{Connection, params};

use crate::{workspaces_model::SavedCopy, workspaces_store::json};

/// Newest first.
pub(crate) fn saved(connection: &Connection, id: WorkspaceId) -> Result<Vec<SavedCopy>> {
    let sql = "SELECT pieces, place, at_ms FROM workspaces_saved WHERE workspace = ?1 ORDER BY id DESC";
    let mut statement = connection.prepare_cached(sql)?;
    let copies = statement.query_map([id.to_string()], |row| {
        Ok(SavedCopy {
            pieces: json(&row.get::<_, String>("pieces")?)?,
            place: json(&row.get::<_, String>("place")?)?,
            at_ms: row.get("at_ms")?,
        })
    })?;
    Ok(copies.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn add(connection: &Connection, id: WorkspaceId, copy: &SavedCopy) -> Result<()> {
    let (pieces, place) = (serde_json::to_string(&copy.pieces)?, serde_json::to_string(&copy.place)?);
    let sql = "INSERT INTO workspaces_saved (workspace, pieces, place, at_ms) VALUES (?1, ?2, ?3, ?4)";
    connection.execute(sql, params![id.to_string(), pieces, place, copy.at_ms])?;
    Ok(())
}

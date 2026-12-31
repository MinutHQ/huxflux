use std::cmp::Reverse;

use huxflux_kernel::{Result, WorkspaceId};
use huxflux_protocol::{Moment, SavedFile};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    workspaces_model::SavedCopy,
    workspaces_store::{json, parsed},
};

const COLUMNS: &str = "id, pieces, file, at_ms, expires_at_ms";

fn copy(row: &Row<'_>) -> rusqlite::Result<SavedCopy> {
    Ok(SavedCopy {
        id: row.get("id")?,
        pieces: json(&row.get::<_, String>("pieces")?)?,
        file: json(&row.get::<_, String>("file")?)?,
        at_ms: row.get("at_ms")?,
        expires_at_ms: row.get("expires_at_ms")?,
    })
}

/// All that the hub has, those with unfinished files of that moment first, then the newest.
pub(crate) fn for_restore(connection: &Connection, id: WorkspaceId, was: &Moment) -> Result<Vec<SavedCopy>> {
    let mut all = saved(connection, id, false)?;
    all.extend(saved(connection, id, true)?);
    all.sort_by_key(|copy| (!copy.pieces.contains(&was.files), Reverse(copy.id)));
    Ok(all)
}

/// Newest first.
pub(crate) fn saved(connection: &Connection, id: WorkspaceId, is_spare: bool) -> Result<Vec<SavedCopy>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM workspaces_saved WHERE workspace = ?1 AND is_spare = ?2 ORDER BY id DESC"
    );
    let mut statement = connection.prepare_cached(&sql)?;
    Ok(statement.query_map(params![id.to_string(), is_spare], copy)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn workspace_of(connection: &Connection, id: i64) -> Result<Option<WorkspaceId>> {
    let mut statement = connection.prepare_cached("SELECT workspace FROM workspaces_saved WHERE id = ?1")?;
    Ok(statement.query_row([id], |row| parsed(row, "workspace")).optional()?.flatten())
}

/// Without those that a worker still needs to go on.
pub(crate) fn expired(connection: &Connection, now_ms: i64) -> Result<Vec<(WorkspaceId, i64)>> {
    let sql = "SELECT workspace, id FROM workspaces_saved WHERE expires_at_ms <= ?1 AND workspace NOT IN
               (SELECT id FROM workspaces WHERE state = 'planned') ORDER BY id";
    let mut statement = connection.prepare_cached(sql)?;
    let all = statement.query_map([now_ms], |row| Ok((parsed(row, "workspace")?, row.get("id")?)))?;
    let all = all.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(all.into_iter().filter_map(|(workspace, id)| Some((workspace?, id))).collect())
}

pub(crate) struct NewCopy {
    pub(crate) pieces: Vec<String>,
    pub(crate) file: SavedFile,
    pub(crate) at_ms: i64,
    pub(crate) expires_at_ms: i64,
    pub(crate) is_spare: bool,
}

pub(crate) fn add(connection: &Connection, workspace: WorkspaceId, new: NewCopy) -> Result<SavedCopy> {
    let NewCopy { pieces, file, at_ms, expires_at_ms, is_spare } = new;
    let sql = "INSERT INTO workspaces_saved (workspace, pieces, file, at_ms, expires_at_ms, is_spare)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    let (names, place) = (serde_json::to_string(&pieces)?, serde_json::to_string(&file)?);
    connection.execute(sql, params![workspace.to_string(), names, place, at_ms, expires_at_ms, is_spare])?;
    Ok(SavedCopy { id: connection.last_insert_rowid(), pieces, file, at_ms, expires_at_ms })
}

pub(crate) fn remove(connection: &Connection, id: i64) -> Result<()> {
    connection.execute("DELETE FROM workspaces_saved WHERE id = ?1", [id])?;
    Ok(())
}

/// From now on, the user sees it.
pub(crate) fn show(connection: &Connection, id: i64) -> Result<()> {
    connection.execute("UPDATE workspaces_saved SET is_spare = 0 WHERE id = ?1", [id])?;
    Ok(())
}

pub(crate) fn save_moment(connection: &Connection, id: WorkspaceId, now: &Moment, at_ms: i64) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO workspaces_moments (workspace, revision, files, at_ms)
               VALUES (?1, ?2, ?3, ?4)";
    connection.execute(sql, params![id.to_string(), now.revision, now.files, at_ms])?;
    Ok(())
}

/// A machine can report late what it published before. If something came clearly later, the line has newer work.
const LATE_MS: i64 = 60_000;

pub(crate) fn moment(connection: &Connection, id: WorkspaceId) -> Result<Option<Moment>> {
    let sql = "SELECT revision, files FROM workspaces_moments m WHERE workspace = ?1 AND NOT EXISTS
               (SELECT 1 FROM workspaces_published p WHERE p.workspace = m.workspace AND p.at_ms > m.at_ms + ?2)";
    let row = |row: &Row<'_>| Ok(Moment { revision: row.get("revision")?, files: row.get("files")? });
    Ok(connection.prepare_cached(sql)?.query_row(params![id.to_string(), LATE_MS], row).optional()?)
}

pub(crate) fn forget_moment(connection: &Connection, id: WorkspaceId) -> Result<()> {
    connection.execute("DELETE FROM workspaces_moments WHERE workspace = ?1", [id.to_string()])?;
    Ok(())
}

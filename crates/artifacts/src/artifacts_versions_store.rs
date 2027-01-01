//! Questions about all versions of one artifact.

use huxflux_kernel::{ArtifactId, Result};
use rusqlite::Connection;

pub(crate) fn is_deleted(connection: &Connection, id: ArtifactId, hash: &str) -> Result<bool> {
    let sql =
        "SELECT EXISTS (SELECT 1 FROM artifacts_versions WHERE artifact = ?1 AND hash = ?2 AND deleted = 1)";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string(), hash.into()], |row| row.get(0))?)
}

/// Without those that people made by editing.
pub(crate) fn count_published(connection: &Connection, id: ArtifactId) -> Result<u32> {
    let sql =
        "SELECT coalesce(max(number), 0) - count(edited_by) FROM artifacts_versions WHERE artifact = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], |row| row.get(0))?)
}

/// Also counts those that were deleted, so that no number means two things.
pub(crate) fn next_number(connection: &Connection, id: ArtifactId) -> Result<u32> {
    let sql = "SELECT coalesce(max(number), 0) + 1 FROM artifacts_versions WHERE artifact = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], |row| row.get(0))?)
}

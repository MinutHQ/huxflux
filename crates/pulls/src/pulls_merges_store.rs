use huxflux_kernel::{PullId, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::pulls_merge::UserMerge;

/// With the time until which the request can still be on its way.
pub(crate) fn merge(connection: &Connection, pull: PullId) -> Result<Option<(UserMerge, i64)>> {
    let sql = "SELECT merge, busy_until_ms FROM pulls_merges WHERE pull = ?1";
    let found = connection
        .prepare_cached(sql)?
        .query_row([pull.to_string()], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))
        .optional()?;
    found.map(|(merge, busy_until_ms)| Ok((serde_json::from_str(&merge)?, busy_until_ms))).transpose()
}

pub(crate) fn save_merge(
    connection: &Connection,
    pull: PullId,
    merge: &UserMerge,
    busy_until_ms: i64,
) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO pulls_merges (pull, merge, busy_until_ms) VALUES (?1, ?2, ?3)";
    connection.execute(sql, params![pull.to_string(), serde_json::to_string(merge)?, busy_until_ms])?;
    Ok(())
}

pub(crate) fn delete_merge(connection: &Connection, pull: PullId) -> Result<()> {
    connection.execute("DELETE FROM pulls_merges WHERE pull = ?1", [pull.to_string()])?;
    Ok(())
}

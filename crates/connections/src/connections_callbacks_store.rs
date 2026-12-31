use huxflux_kernel::{ConnectionId, OutsideRequestId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    connections_callbacks_model::Callback,
    connections_store::{broken, id},
};

/// `url` and `proof` are secrets of the outside agent, so they are encrypted.
const COLUMNS: &str = "SELECT connection, request, id, unseal(url, request || ':' || id) AS url,
                    unseal(proof, request || ':' || id) AS proof, changes, failures
                    FROM connections_callbacks";

fn callback(row: &Row<'_>) -> rusqlite::Result<Callback> {
    Ok(Callback {
        connection: id(row, "connection")?,
        request: id(row, "request")?,
        id: row.get("id")?,
        url: row.get::<_, String>("url")?.parse().map_err(broken)?,
        proof: serde_json::from_str(&row.get::<_, String>("proof")?).map_err(broken)?,
        changes: row.get("changes")?,
        failures: row.get("failures")?,
    })
}

/// Another one with the same ID is replaced, and what was due stays due.
pub(crate) fn save(connection: &Connection, one: &Callback) -> Result<()> {
    connection.execute(
        "INSERT INTO connections_callbacks (connection, request, id, url, proof)
         VALUES (?1, ?2, ?3, seal(?4, ?2 || ':' || ?3), seal(?5, ?2 || ':' || ?3))
         ON CONFLICT (request, id) DO UPDATE SET url = excluded.url, proof = excluded.proof",
        params![
            one.connection.to_string(),
            one.request.to_string(),
            one.id,
            one.url.as_str(),
            serde_json::to_string(&one.proof)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn of_request(connection: &Connection, request: OutsideRequestId) -> Result<Vec<Callback>> {
    let mut statement = connection.prepare_cached(&format!("{COLUMNS} WHERE request = ?1 ORDER BY id"))?;
    Ok(statement.query_map([request.to_string()], callback)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn remove(connection: &Connection, request: OutsideRequestId, id: &str) -> Result<()> {
    let sql = "DELETE FROM connections_callbacks WHERE request = ?1 AND id = ?2";
    connection.prepare_cached(sql)?.execute([&request.to_string(), id])?;
    Ok(())
}

pub(crate) fn remove_all_of(connection: &Connection, owner: ConnectionId) -> Result<()> {
    connection.execute("DELETE FROM connections_callbacks WHERE connection = ?1", [owner.to_string()])?;
    Ok(())
}

/// A change is a reason to try again, also where the hub had given up.
pub(crate) fn changed(connection: &Connection, request: OutsideRequestId, now_ms: i64) -> Result<()> {
    let sql = "UPDATE connections_callbacks SET changes = changes + 1, failures = 0, due_at_ms = ?2
               WHERE request = ?1";
    connection.prepare_cached(sql)?.execute(params![request.to_string(), now_ms])?;
    Ok(())
}

pub(crate) fn due(connection: &Connection, now_ms: i64, limit: u32) -> Result<Vec<Callback>> {
    let sql = format!("{COLUMNS} WHERE due_at_ms <= ?1 ORDER BY due_at_ms, request, id LIMIT ?2");
    let mut statement = connection.prepare_cached(&sql)?;
    Ok(statement.query_map(params![now_ms, limit], callback)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn next_due(connection: &Connection) -> Result<Option<i64>> {
    let sql = "SELECT min(due_at_ms) FROM connections_callbacks WHERE due_at_ms IS NOT NULL";
    Ok(connection.prepare_cached(sql)?.query_row([], |row| row.get(0)).optional()?.flatten())
}

/// When to call next. Does nothing if there was a change since `one` was read, which is due already.
pub(crate) fn plan(
    connection: &Connection,
    one: &Callback,
    failures: usize,
    due_at_ms: Option<i64>,
) -> Result<()> {
    let sql = "UPDATE connections_callbacks SET failures = ?3, due_at_ms = ?4
               WHERE request = ?1 AND id = ?2 AND changes = ?5";
    let failures = i64::try_from(failures).unwrap_or(i64::MAX);
    let values = params![one.request.to_string(), one.id, failures, due_at_ms, one.changes];
    connection.prepare_cached(sql)?.execute(values)?;
    Ok(())
}

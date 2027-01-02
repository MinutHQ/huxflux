use std::collections::BTreeMap;

use huxflux_kernel::Result;
use rusqlite::Connection;

pub(crate) fn since(connection: &Connection) -> Result<BTreeMap<String, i64>> {
    let mut statement = connection.prepare_cached("SELECT key, since_ms FROM attention_since")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn add(connection: &Connection, key: &str, since_ms: i64) -> Result<()> {
    let sql = "INSERT OR IGNORE INTO attention_since (key, since_ms) VALUES (?1, ?2)";
    connection.prepare_cached(sql)?.execute((key, since_ms))?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, key: &str) -> Result<()> {
    connection.prepare_cached("DELETE FROM attention_since WHERE key = ?1")?.execute([key])?;
    Ok(())
}

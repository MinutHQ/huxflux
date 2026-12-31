use std::collections::BTreeMap;

use huxflux_kernel::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::importer_model::{Counts, Import, ImportState, Kind, NewImport, Odd};

pub(crate) type Known = BTreeMap<String, String>;

/// Earlier IDs to ours.
pub(crate) fn known(connection: &Connection, kind: Kind) -> Result<Known> {
    let mut query = connection.prepare_cached("SELECT earlier, id FROM importer_things WHERE kind = ?1")?;
    let rows = query.query_map([kind.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn find(connection: &Connection, kind: Kind, earlier: &str) -> Result<Option<String>> {
    let sql = "SELECT id FROM importer_things WHERE kind = ?1 AND earlier = ?2";
    let found = connection.prepare_cached(sql)?.query_row([kind.as_str(), earlier], |row| row.get(0));
    Ok(found.optional()?)
}

pub(crate) fn add(connection: &Connection, kind: Kind, earlier: &str, id: &str) -> Result<()> {
    let sql = "INSERT INTO importer_things (kind, earlier, id) VALUES (?1, ?2, ?3)";
    connection.prepare_cached(sql)?.execute([kind.as_str(), earlier, id])?;
    Ok(())
}

pub(crate) fn begin(connection: &Connection, new: &NewImport, now_ms: i64) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO importer_run (one, folder, machine, state, started_at_ms)
               VALUES (1, ?1, ?2, ?3, ?4)";
    let running = ImportState::Running.as_str();
    connection.execute(sql, params![new.folder, new.machine.to_string(), running, now_ms])?;
    Ok(())
}

pub(crate) fn set_total(connection: &Connection, total: u64) -> Result<()> {
    connection.execute("UPDATE importer_run SET done = 0, total = ?1", [total])?;
    Ok(())
}

pub(crate) fn count_one(connection: &Connection) -> Result<()> {
    connection.prepare_cached("UPDATE importer_run SET done = done + 1")?.execute([])?;
    Ok(())
}

pub(crate) fn end(
    connection: &Connection,
    state: ImportState,
    problem: Option<&str>,
    odd: &[Odd],
    now_ms: i64,
) -> Result<()> {
    let sql = "UPDATE importer_run SET state = ?1, problem = ?2, odd = ?3, ended_at_ms = ?4";
    connection.execute(sql, params![state.as_str(), problem, serde_json::to_string(odd)?, now_ms])?;
    Ok(())
}

pub(crate) fn import(connection: &Connection) -> Result<Option<Import>> {
    let sql = "SELECT r.*, (SELECT count(*) FROM importer_things WHERE kind = 'repository') AS repositories,
               (SELECT count(*) FROM importer_things WHERE kind = 'agent') AS conversations,
               (SELECT count(*) FROM importer_things WHERE kind = 'task') AS tasks FROM importer_run r";
    connection.prepare_cached(sql)?.query_row([], import_row).optional().map_err(Error::from)
}

fn import_row(row: &Row<'_>) -> rusqlite::Result<Import> {
    let wrong = |error: Box<dyn std::error::Error + Send + Sync>| {
        rusqlite::Error::FromSqlConversionFailure(0, Type::Text, error)
    };
    let state: String = row.get("state")?;
    let odd: String = row.get("odd")?;
    let machine: String = row.get("machine")?;
    Ok(Import {
        folder: row.get("folder")?,
        machine: machine.parse().map_err(|_| wrong("not a machine".into()))?,
        state: ImportState::ALL
            .into_iter()
            .find(|known| known.as_str() == state)
            .ok_or_else(|| wrong("not a state".into()))?,
        done: row.get("done")?,
        total: row.get("total")?,
        problem: row.get("problem")?,
        odd: serde_json::from_str(&odd).map_err(|error| wrong(error.into()))?,
        imported: Counts {
            repositories: row.get("repositories")?,
            conversations: row.get("conversations")?,
            tasks: row.get("tasks")?,
        },
        started_at_ms: row.get("started_at_ms")?,
        ended_at_ms: row.get("ended_at_ms")?,
    })
}

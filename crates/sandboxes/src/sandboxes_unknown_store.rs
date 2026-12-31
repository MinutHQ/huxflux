use huxflux_kernel::{Result, SandboxId};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::sandboxes_model::Unknown;

fn unknown(row: &Row<'_>) -> rusqlite::Result<Unknown> {
    let wrong = |error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, error);
    Ok(Unknown {
        id: row.get::<_, String>("id")?.parse().map_err(|error| wrong(Box::new(error)))?,
        kind: row.get("kind")?,
        fate: serde_json::from_value(row.get::<_, String>("fate")?.into())
            .map_err(|error| wrong(Box::new(error)))?,
        is_there: row.get("is_there")?,
        is_running: row.get("is_running")?,
        since_ms: row.get("since_ms")?,
        problem: row.get("problem")?,
    })
}

pub(crate) fn all(connection: &Connection) -> Result<Vec<Unknown>> {
    let mut statement = connection.prepare_cached("SELECT * FROM sandboxes_unknown ORDER BY id")?;
    Ok(statement.query_map([], unknown)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn find(connection: &Connection, id: SandboxId) -> Result<Option<Unknown>> {
    let mut statement = connection.prepare_cached("SELECT * FROM sandboxes_unknown WHERE id = ?1")?;
    Ok(statement.query_row([id.to_string()], unknown).optional()?)
}

pub(crate) fn save(connection: &Connection, one: &Unknown) -> Result<()> {
    connection.execute(
        "INSERT OR REPLACE INTO sandboxes_unknown (id, kind, fate, is_there, is_running, since_ms, problem)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            one.id.to_string(),
            one.kind,
            serde_json::to_value(one.fate)?.as_str(),
            one.is_there,
            one.is_running,
            one.since_ms,
            one.problem,
        ],
    )?;
    Ok(())
}

use huxflux_kernel::{ArtifactKeyId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::access_artifact_keys_model::ArtifactKey;

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn artifact_key(row: &Row<'_>) -> rusqlite::Result<ArtifactKey> {
    Ok(ArtifactKey {
        id: row.get::<_, String>("id")?.parse().map_err(broken)?,
        name: row.get("name")?,
        reach: serde_json::from_str(&row.get::<_, String>("reach")?).map_err(broken)?,
        can: serde_json::from_str(&row.get::<_, String>("can")?).map_err(broken)?,
        created_at_ms: row.get("created_at_ms")?,
        last_used_at_ms: row.get("last_used_at_ms")?,
    })
}

pub(crate) fn keys(connection: &Connection) -> Result<Vec<ArtifactKey>> {
    let sql = "SELECT * FROM access_artifact_keys ORDER BY id";
    Ok(connection.prepare_cached(sql)?.query_map([], artifact_key)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn with_token(connection: &Connection, token_hash: &str) -> Result<Option<ArtifactKey>> {
    let sql = "SELECT * FROM access_artifact_keys WHERE token_hash = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([token_hash], artifact_key).optional()?)
}

pub(crate) fn find(connection: &Connection, id: ArtifactKeyId) -> Result<Option<ArtifactKey>> {
    let sql = "SELECT * FROM access_artifact_keys WHERE id = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], artifact_key).optional()?)
}

pub(crate) fn add(connection: &Connection, one: &ArtifactKey, token_hash: &str) -> Result<()> {
    let sql = "INSERT INTO access_artifact_keys (id, name, token_hash, reach, can, created_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    let (reach, can) = (serde_json::to_string(&one.reach)?, serde_json::to_string(&one.can)?);
    connection
        .execute(sql, params![one.id.to_string(), one.name, token_hash, reach, can, one.created_at_ms])?;
    Ok(())
}

pub(crate) fn save(connection: &Connection, one: &ArtifactKey) -> Result<()> {
    let sql = "UPDATE access_artifact_keys SET name = ?2, reach = ?3, can = ?4 WHERE id = ?1";
    let (reach, can) = (serde_json::to_string(&one.reach)?, serde_json::to_string(&one.can)?);
    connection.execute(sql, params![one.id.to_string(), one.name, reach, can])?;
    Ok(())
}

pub(crate) fn used(connection: &Connection, id: ArtifactKeyId, now_ms: i64) -> Result<()> {
    let sql = "UPDATE access_artifact_keys SET last_used_at_ms = ?2 WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), now_ms])?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, id: ArtifactKeyId) -> Result<bool> {
    Ok(connection.execute("DELETE FROM access_artifact_keys WHERE id = ?1", [id.to_string()])? > 0)
}

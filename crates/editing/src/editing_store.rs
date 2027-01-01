use std::str::FromStr;

use huxflux_commonartifacts::By;
use huxflux_kernel::{ArtifactId, DocumentId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

/// A row of `editing_documents`, without its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Saved {
    pub(crate) artifact: ArtifactId,
    pub(crate) id: DocumentId,
    pub(crate) version: u32,
    pub(crate) deleted: u32,
    pub(crate) changed_since_ms: Option<i64>,
    pub(crate) changed_at_ms: Option<i64>,
    pub(crate) used_at_ms: i64,
}

fn parsed<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    let broken = |error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error));
    row.get::<_, String>(column)?.parse().map_err(broken)
}

fn saved_row(row: &Row<'_>) -> rusqlite::Result<Saved> {
    Ok(Saved {
        artifact: parsed(row, "artifact")?,
        id: parsed(row, "id")?,
        version: row.get("version")?,
        deleted: row.get("deleted")?,
        changed_since_ms: row.get("changed_since_ms")?,
        changed_at_ms: row.get("changed_at_ms")?,
        used_at_ms: row.get("used_at_ms")?,
    })
}

const FIELDS: &str = "artifact, id, version, deleted, changed_since_ms, changed_at_ms, used_at_ms";

pub(crate) fn saved(connection: &Connection, artifact: ArtifactId) -> Result<Option<Saved>> {
    let sql = format!("SELECT {FIELDS} FROM editing_documents WHERE artifact = ?1");
    Ok(connection.query_row(&sql, [artifact.to_string()], saved_row).optional()?)
}

pub(crate) fn all_saved(connection: &Connection) -> Result<Vec<Saved>> {
    let mut query = connection.prepare_cached(&format!("SELECT {FIELDS} FROM editing_documents"))?;
    let rows = query.query_map([], saved_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The content, and what was changed since.
pub(crate) fn content(connection: &Connection, artifact: ArtifactId) -> Result<(Vec<u8>, Vec<Vec<u8>>)> {
    let id = artifact.to_string();
    let sql = "SELECT content FROM editing_documents WHERE artifact = ?1";
    let content = connection.query_row(sql, [&id], |row| row.get(0))?;
    let sql = "SELECT content FROM editing_changes WHERE artifact = ?1 ORDER BY number";
    let mut query = connection.prepare_cached(sql)?;
    let changes = query.query_map([&id], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok((content, changes))
}

/// Replaces another one of the same artifact, with everybody who was in it.
pub(crate) fn add(connection: &Connection, new: &Saved, content: &[u8]) -> Result<()> {
    remove(connection, new.artifact)?;
    let sql =
        "INSERT INTO editing_documents (artifact, id, version, deleted, content, next_editor, used_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)";
    let Saved { artifact, id, version, deleted, used_at_ms, .. } = new;
    let values = params![artifact.to_string(), id.to_string(), version, deleted, content, used_at_ms];
    connection.execute(sql, values)?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, artifact: ArtifactId) -> Result<()> {
    for table in ["editing_documents", "editing_changes", "editing_editors"] {
        connection.execute(&format!("DELETE FROM {table} WHERE artifact = ?1"), [artifact.to_string()])?;
    }
    Ok(())
}

/// A number that nobody had in this document.
pub(crate) fn next_editor(connection: &Connection, artifact: ArtifactId) -> Result<u64> {
    let sql = "UPDATE editing_documents SET next_editor = next_editor + 1 WHERE artifact = ?1
               RETURNING next_editor - 1";
    Ok(connection.prepare_cached(sql)?.query_row([artifact.to_string()], |row| row.get(0))?)
}

pub(crate) fn add_change(connection: &Connection, artifact: ArtifactId, content: &[u8]) -> Result<()> {
    let sql = "INSERT INTO editing_changes (artifact, content) VALUES (?1, ?2)";
    connection.prepare_cached(sql)?.execute(params![artifact.to_string(), content])?;
    Ok(())
}

/// Something in it isn't in a version of the artifact yet.
pub(crate) fn mark_changed(connection: &Connection, artifact: ArtifactId, now_ms: i64) -> Result<()> {
    let sql = "UPDATE editing_documents SET changed_at_ms = ?2, used_at_ms = ?2,
                   changed_since_ms = coalesce(changed_since_ms, ?2) WHERE artifact = ?1";
    connection.prepare_cached(sql)?.execute(params![artifact.to_string(), now_ms])?;
    Ok(())
}

pub(crate) fn mark_used(connection: &Connection, artifact: ArtifactId, now_ms: i64) -> Result<()> {
    let sql = "UPDATE editing_documents SET used_at_ms = ?2 WHERE artifact = ?1";
    connection.execute(sql, params![artifact.to_string(), now_ms])?;
    Ok(())
}

pub(crate) fn set_version(connection: &Connection, artifact: ArtifactId, version: u32) -> Result<()> {
    let sql = "UPDATE editing_documents SET version = ?2 WHERE artifact = ?1";
    connection.execute(sql, params![artifact.to_string(), version])?;
    Ok(())
}

/// Everything is in a version now, so the single changes can go.
pub(crate) fn settle(connection: &Connection, artifact: ArtifactId, content: &[u8]) -> Result<()> {
    let id = artifact.to_string();
    let sql = "UPDATE editing_documents SET content = ?2, changed_at_ms = NULL, changed_since_ms = NULL
               WHERE artifact = ?1";
    connection.execute(sql, params![id, content])?;
    connection.execute("DELETE FROM editing_changes WHERE artifact = ?1", [&id])?;
    connection.execute("UPDATE editing_editors SET took_part = 0 WHERE artifact = ?1", [&id])?;
    Ok(())
}

pub(crate) fn add_editor(
    connection: &Connection,
    artifact: ArtifactId,
    editor: u64,
    holder: &str,
    by: &By,
) -> Result<()> {
    let sql = "INSERT INTO editing_editors (artifact, editor, holder, author) VALUES (?1, ?2, ?3, ?4)";
    connection.execute(sql, params![artifact.to_string(), editor, holder, serde_json::to_string(by)?])?;
    Ok(())
}

/// Who may go on as this editor.
pub(crate) fn holder(connection: &Connection, artifact: ArtifactId, editor: u64) -> Result<Option<String>> {
    let sql = "SELECT holder FROM editing_editors WHERE artifact = ?1 AND editor = ?2";
    let mut found = connection.prepare_cached(sql)?;
    Ok(found.query_row(params![artifact.to_string(), editor], |row| row.get(0)).optional()?)
}

pub(crate) fn took_part(connection: &Connection, artifact: ArtifactId, editor: u64) -> Result<()> {
    let sql =
        "UPDATE editing_editors SET took_part = 1 WHERE artifact = ?1 AND editor = ?2 AND NOT took_part";
    connection.prepare_cached(sql)?.execute(params![artifact.to_string(), editor])?;
    Ok(())
}

/// Everyone who changed something since the last version, each once.
pub(crate) fn authors(connection: &Connection, artifact: ArtifactId) -> Result<Vec<By>> {
    let sql = "SELECT author FROM editing_editors WHERE artifact = ?1 AND took_part ORDER BY editor";
    let mut query = connection.prepare_cached(sql)?;
    let found = query.query_map([artifact.to_string()], |row| row.get::<_, String>(0))?;
    let mut authors: Vec<By> = Vec::new();
    for author in found {
        let author = serde_json::from_str(&author?)?;
        if !authors.contains(&author) {
            authors.push(author);
        }
    }
    Ok(authors)
}

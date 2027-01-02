use std::str::FromStr;

use huxflux_commonartifacts::{By, Kept};
use huxflux_kernel::{ArtifactId, RecordId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::artifacts_store::Key;

/// The most in one answer.
const MOST: usize = 200;
/// The values of one answer, or a page could ask for a lot of memory with each request.
const MOST_BYTES: u64 = 1024 * 1024;

/// What a page saved, or what is left of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Saved {
    pub(crate) number: i64,
    pub(crate) id: RecordId,
    pub(crate) person: String,
    pub(crate) by_agent: bool,
    pub(crate) only_own: bool,
    /// Missing once it is removed.
    pub(crate) value: Option<Value>,
    pub(crate) author: By,
    pub(crate) changed_by: Option<By>,
    pub(crate) rev: u64,
    pub(crate) change: i64,
    pub(crate) created_at_ms: i64,
}

impl Saved {
    pub(crate) fn kept(&self) -> Kept<'_> {
        Kept { person: &self.person, is_by_agent: self.by_agent, is_only_own: self.only_own }
    }
}

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn json<T: DeserializeOwned>(text: Option<String>) -> rusqlite::Result<Option<T>> {
    text.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)
}

fn saved(row: &Row<'_>) -> rusqlite::Result<Saved> {
    Ok(Saved {
        number: row.get("number")?,
        id: RecordId::from_str(&row.get::<_, String>("id")?).map_err(broken)?,
        person: row.get("person")?,
        by_agent: row.get("by_agent")?,
        only_own: row.get("only_own")?,
        value: json(row.get("value")?)?,
        author: json(Some(row.get("author")?))?.unwrap_or_default(),
        changed_by: json(row.get("changed_by")?)?,
        rev: row.get("rev")?,
        change: row.get("change")?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

/// The number of the newest change, and the oldest one that is still known.
pub(crate) fn changes(connection: &Connection, artifact: ArtifactId) -> Result<(i64, i64)> {
    let sql = "SELECT newest, oldest FROM artifacts_changes WHERE artifact = ?1";
    let read = |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?));
    Ok(connection
        .prepare_cached(sql)?
        .query_row([artifact.to_string()], read)
        .optional()?
        .unwrap_or_default())
}

pub(crate) fn next_change(connection: &Connection, artifact: ArtifactId) -> Result<i64> {
    let sql = "INSERT INTO artifacts_changes (artifact, newest, oldest) VALUES (?1, 1, 0)
               ON CONFLICT DO UPDATE SET newest = newest + 1 RETURNING newest";
    Ok(connection.prepare_cached(sql)?.query_row([artifact.to_string()], |row| row.get(0))?)
}

/// Everyone who follows its records has to load them again.
pub(crate) fn start_again(connection: &Connection, artifact: ArtifactId) -> Result<()> {
    let newest = next_change(connection, artifact)?;
    let sql = "UPDATE artifacts_changes SET oldest = ?2 WHERE artifact = ?1";
    connection.execute(sql, params![artifact.to_string(), newest])?;
    Ok(())
}

pub(crate) fn add(
    connection: &Connection,
    artifact: ArtifactId,
    collection: &str,
    new: &Saved,
    key: Option<&Key>,
) -> Result<()> {
    let sql = "INSERT INTO artifacts_records
               (id, artifact, collection, person, by_agent, only_own, value, author, key, rev, change,
                created_at_ms, changed_at_ms, key_for)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, ?13)";
    connection.prepare_cached(sql)?.execute(params![
        new.id.to_string(),
        artifact.to_string(),
        collection,
        new.person,
        new.by_agent,
        new.only_own,
        new.value.as_ref().map(Value::to_string),
        serde_json::to_string(&new.author)?,
        key.map(|key| &key.key),
        new.rev,
        new.change,
        new.created_at_ms,
        key.map(|key| &key.is_for),
    ])?;
    Ok(())
}

/// Without a `value`, it is removed, and its key can be used again.
pub(crate) fn change(connection: &Connection, new: &Saved, now_ms: i64) -> Result<()> {
    let sql = "UPDATE artifacts_records SET value = ?2, changed_by = ?3, rev = ?4, change = ?5,
               changed_at_ms = ?6, key = CASE WHEN ?2 IS NULL THEN NULL ELSE key END WHERE id = ?1";
    let value = new.value.as_ref().map(Value::to_string);
    let changed_by = new.changed_by.as_ref().map(serde_json::to_string).transpose()?;
    let values = params![new.id.to_string(), value, changed_by, new.rev, new.change, now_ms];
    connection.prepare_cached(sql)?.execute(values)?;
    Ok(())
}

pub(crate) fn record(
    connection: &Connection,
    artifact: ArtifactId,
    collection: &str,
    id: RecordId,
) -> Result<Option<Saved>> {
    let sql = "SELECT * FROM artifacts_records
               WHERE artifact = ?1 AND collection = ?2 AND id = ?3 AND value IS NOT NULL";
    let values = params![artifact.to_string(), collection, id.to_string()];
    Ok(connection.prepare_cached(sql)?.query_row(values, saved).optional()?)
}

/// With what its request was about.
pub(crate) fn with_key(
    connection: &Connection,
    artifact: ArtifactId,
    collection: &str,
    person: &str,
    key: &str,
) -> Result<Option<(Saved, String)>> {
    let sql = "SELECT * FROM artifacts_records
               WHERE artifact = ?1 AND collection = ?2 AND person = ?3 AND key = ?4";
    let values = params![artifact.to_string(), collection, person, key];
    let read = |row: &Row<'_>| Ok((saved(row)?, row.get::<_, Option<_>>("key_for")?.unwrap_or_default()));
    Ok(connection.prepare_cached(sql)?.query_row(values, read).optional()?)
}

pub(crate) fn has_one_of(
    connection: &Connection,
    artifact: ArtifactId,
    collection: &str,
    person: &str,
) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM artifacts_records
               WHERE artifact = ?1 AND collection = ?2 AND person = ?3 AND value IS NOT NULL)";
    let values = params![artifact.to_string(), collection, person];
    Ok(connection.prepare_cached(sql)?.query_row(values, |row| row.get(0))?)
}

pub(crate) fn count(connection: &Connection, artifact: ArtifactId) -> Result<u32> {
    let sql = "SELECT count(*) FROM artifacts_records WHERE artifact = ?1 AND value IS NOT NULL";
    Ok(connection.prepare_cached(sql)?.query_row([artifact.to_string()], |row| row.get(0))?)
}

/// As many as fit into one answer, and whether there can be more.
pub(crate) type Part = (Vec<Saved>, bool);

/// The oldest first.
pub(crate) fn records(
    connection: &Connection,
    artifact: ArtifactId,
    collection: &str,
    after: i64,
) -> Result<Part> {
    let sql = "SELECT *, length(value) AS size FROM artifacts_records WHERE artifact = ?1 AND collection = ?2
               AND number > ?3 AND value IS NOT NULL ORDER BY number LIMIT ?4";
    part(connection, sql, artifact, collection, after)
}

/// In the order in which they changed, also what was removed.
pub(crate) fn changed(
    connection: &Connection,
    artifact: ArtifactId,
    collection: &str,
    after: i64,
) -> Result<Part> {
    let sql = "SELECT *, length(value) AS size FROM artifacts_records WHERE artifact = ?1 AND collection = ?2
               AND change > ?3 ORDER BY change LIMIT ?4";
    part(connection, sql, artifact, collection, after)
}

fn part(
    connection: &Connection,
    sql: &str,
    artifact: ArtifactId,
    collection: &str,
    after: i64,
) -> Result<Part> {
    let mut select = connection.prepare_cached(sql)?;
    let mut rows = select.query(params![artifact.to_string(), collection, after, MOST])?;
    let (mut found, mut bytes) = (Vec::new(), 0);
    while let Some(row) = rows.next()? {
        found.push(saved(row)?);
        bytes += row.get::<_, Option<u64>>("size")?.unwrap_or_default();
        if bytes >= MOST_BYTES {
            return Ok((found, true));
        }
    }
    let can_be_more = found.len() == MOST;
    Ok((found, can_be_more))
}

/// What is there now stays with whoever added it, whatever later versions say.
pub(crate) fn keep_own(connection: &Connection, artifact: ArtifactId, collection: &str) -> Result<()> {
    let sql = "UPDATE artifacts_records SET only_own = 1 WHERE artifact = ?1 AND collection = ?2";
    connection.execute(sql, params![artifact.to_string(), collection])?;
    Ok(())
}

/// Forgets what was removed before then, also in what followers can still ask about.
pub(crate) fn forget_removed(connection: &Connection, before_ms: i64) -> Result<()> {
    let old = "value IS NULL AND changed_at_ms < ?1";
    let sql = format!(
        "UPDATE artifacts_changes SET oldest = max(oldest, found.change) FROM
         (SELECT artifact, max(change) AS change FROM artifacts_records WHERE {old} GROUP BY artifact) AS found
         WHERE artifacts_changes.artifact = found.artifact"
    );
    connection.execute(&sql, [before_ms])?;
    connection.execute(&format!("DELETE FROM artifacts_records WHERE {old}"), [before_ms])?;
    Ok(())
}

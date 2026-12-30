use std::str::FromStr;

use huxflux_kernel::{AgentId, ArtifactId, CommentId, ProjectId, Result};
use rusqlite::{Connection, Params, Row, params, types::Type};

use crate::artifacts_model::{Artifact, Comment, Version};

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    row.get::<_, String>(column)?.parse().map_err(broken)
}

fn many<T>(
    connection: &Connection,
    sql: &str,
    values: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut query = connection.prepare_cached(sql)?;
    let rows = query.query_map(values, read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn artifact_row(row: &Row<'_>) -> rusqlite::Result<Artifact> {
    let project: Option<String> = row.get("project")?;
    Ok(Artifact {
        id: id(row, "id")?,
        number: row.get("number")?,
        kind: row.get("kind")?,
        title: row.get("title")?,
        agent: id(row, "agent")?,
        project: project.map(|project| project.parse().map_err(broken)).transpose()?,
        version: row.get("version")?,
        created_at_ms: row.get("created_at_ms")?,
        updated_at_ms: row.get("updated_at_ms")?,
    })
}

fn version_row(row: &Row<'_>) -> rusqlite::Result<Version> {
    Ok(Version {
        number: row.get("number")?,
        hash: row.get("hash")?,
        size: row.get("size")?,
        made_by: id(row, "made_by")?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

fn comment_row(row: &Row<'_>) -> rusqlite::Result<Comment> {
    let place: Option<String> = row.get("place")?;
    Ok(Comment {
        id: id(row, "id")?,
        version: row.get("version")?,
        place: place.map(|place| serde_json::from_str(&place)).transpose().map_err(broken)?,
        text: row.get("text")?,
        created_at_ms: row.get("created_at_ms")?,
        sent_at_ms: row.get("sent_at_ms")?,
    })
}

pub(crate) fn artifact(connection: &Connection, id: ArtifactId) -> Result<Option<Artifact>> {
    Ok(many(connection, "SELECT * FROM artifacts WHERE id = ?1", [id.to_string()], artifact_row)?.pop())
}

pub(crate) fn artifact_with_number(connection: &Connection, number: u32) -> Result<Option<Artifact>> {
    Ok(many(connection, "SELECT * FROM artifacts WHERE number = ?1", [number], artifact_row)?.pop())
}

/// The newest first. An agent's `project` widens the search instead of narrowing it, if `either` is set.
pub(crate) fn artifacts(
    connection: &Connection,
    agent: Option<AgentId>,
    project: Option<ProjectId>,
    either: bool,
    before: Option<u32>,
    limit: u32,
) -> Result<Vec<Artifact>> {
    let how = if either {
        "(agent = ?1 OR project = ?2)"
    } else {
        "(?1 IS NULL OR agent = ?1) AND (?2 IS NULL OR project = ?2)"
    };
    let sql = format!(
        "SELECT * FROM artifacts WHERE {how} AND (?3 IS NULL OR number < ?3) ORDER BY number DESC LIMIT ?4"
    );
    let (agent, project) = (agent.map(|id| id.to_string()), project.map(|id| id.to_string()));
    many(connection, &sql, params![agent, project, before, limit], artifact_row)
}

pub(crate) fn count_of(connection: &Connection, agent: AgentId) -> Result<u32> {
    let sql = "SELECT count(*) FROM artifacts WHERE agent = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([agent.to_string()], |row| row.get(0))?)
}

pub(crate) fn newest_of(connection: &Connection, agent: AgentId) -> Result<Option<Artifact>> {
    let sql = "SELECT * FROM artifacts WHERE agent = ?1 ORDER BY number DESC LIMIT 1";
    Ok(many(connection, sql, [agent.to_string()], artifact_row)?.pop())
}

/// Returns its number.
pub(crate) fn add(connection: &Connection, new: &Artifact) -> Result<u32> {
    let sql = "INSERT INTO artifacts (id, agent, project, kind, title, version, created_at_ms, updated_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7) RETURNING number";
    let values = params![
        new.id.to_string(),
        new.agent.to_string(),
        new.project.map(|project| project.to_string()),
        new.kind,
        new.title,
        new.version,
        new.created_at_ms,
    ];
    Ok(connection.prepare_cached(sql)?.query_row(values, |row| row.get(0))?)
}

pub(crate) fn set_newest(connection: &Connection, artifact: &Artifact) -> Result<()> {
    let sql = "UPDATE artifacts SET title = ?2, version = ?3, updated_at_ms = ?4 WHERE id = ?1";
    let Artifact { id, title, version, updated_at_ms, .. } = artifact;
    connection.execute(sql, params![id.to_string(), title, version, updated_at_ms])?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, id: ArtifactId) -> Result<()> {
    connection.execute("DELETE FROM artifacts WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub(crate) fn add_version(
    connection: &Connection,
    artifact: ArtifactId,
    version: &Version,
    manifest: &str,
) -> Result<()> {
    let sql =
        "INSERT INTO artifacts_versions (artifact, number, hash, manifest, size, made_by, created_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
    let Version { number, hash, size, made_by, created_at_ms } = version;
    let (artifact, made_by) = (artifact.to_string(), made_by.to_string());
    connection.execute(sql, params![artifact, number, hash, manifest, size, made_by, created_at_ms])?;
    Ok(())
}

/// The oldest first.
pub(crate) fn versions(connection: &Connection, artifact: ArtifactId) -> Result<Vec<Version>> {
    let sql = "SELECT number, hash, size, made_by, created_at_ms FROM artifacts_versions
               WHERE artifact = ?1 ORDER BY number";
    many(connection, sql, [artifact.to_string()], version_row)
}

/// The hash and the exact bytes.
pub(crate) fn manifest(
    connection: &Connection,
    artifact: ArtifactId,
    number: u32,
) -> Result<Option<(String, String)>> {
    let sql = "SELECT hash, manifest FROM artifacts_versions WHERE artifact = ?1 AND number = ?2";
    let read = |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?));
    Ok(many(connection, sql, params![artifact.to_string(), number], read)?.pop())
}

/// Every artifact of which this agent made a version since then, with the number of its newest one.
pub(crate) fn made_since(
    connection: &Connection,
    agent: AgentId,
    since_ms: i64,
) -> Result<Vec<(Artifact, u32)>> {
    let sql =
        "SELECT a.*, max(v.number) AS made FROM artifacts a JOIN artifacts_versions v ON v.artifact = a.id
               WHERE v.made_by = ?1 AND v.created_at_ms >= ?2 GROUP BY a.number ORDER BY a.number";
    let read = |row: &Row<'_>| Ok((artifact_row(row)?, row.get("made")?));
    many(connection, sql, params![agent.to_string(), since_ms], read)
}

pub(crate) fn add_comment(connection: &Connection, artifact: ArtifactId, comment: &Comment) -> Result<()> {
    let sql = "INSERT INTO artifacts_comments (id, artifact, version, place, text, created_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    let place = comment.place.as_ref().map(serde_json::to_string).transpose()?;
    let Comment { id, version, text, created_at_ms, .. } = comment;
    let (id, artifact) = (id.to_string(), artifact.to_string());
    connection.execute(sql, params![id, artifact, version, place, text, created_at_ms])?;
    Ok(())
}

/// The oldest first.
pub(crate) fn comments(connection: &Connection, artifact: ArtifactId) -> Result<Vec<Comment>> {
    let sql = "SELECT * FROM artifacts_comments WHERE artifact = ?1 ORDER BY id";
    many(connection, sql, [artifact.to_string()], comment_row)
}

/// The artifact it is on, if it wasn't sent yet.
pub(crate) fn unsent(connection: &Connection, comment: CommentId) -> Result<Option<ArtifactId>> {
    let sql = "SELECT artifact FROM artifacts_comments WHERE id = ?1 AND sent_at_ms IS NULL";
    Ok(many(connection, sql, [comment.to_string()], |row| id(row, "artifact"))?.pop())
}

pub(crate) fn remove_comment(connection: &Connection, comment: CommentId) -> Result<()> {
    connection.execute("DELETE FROM artifacts_comments WHERE id = ?1", [comment.to_string()])?;
    Ok(())
}

pub(crate) fn mark_sent(connection: &Connection, artifact: ArtifactId, now_ms: i64) -> Result<()> {
    let sql = "UPDATE artifacts_comments SET sent_at_ms = ?2 WHERE artifact = ?1 AND sent_at_ms IS NULL";
    connection.execute(sql, params![artifact.to_string(), now_ms])?;
    Ok(())
}

/// The most megabytes of a version, and which hidden names can be in it.
pub(crate) fn settings(connection: &Connection) -> Result<Option<(u32, Vec<String>)>> {
    let read = |row: &Row<'_>| {
        let hidden = serde_json::from_str(&row.get::<_, String>("hidden")?).map_err(broken)?;
        Ok((row.get("max_mb")?, hidden))
    };
    Ok(many(connection, "SELECT * FROM artifacts_settings", [], read)?.pop())
}

pub(crate) fn save_settings(connection: &Connection, max_mb: u32, hidden: &[String]) -> Result<()> {
    let sql = "INSERT INTO artifacts_settings (one, max_mb, hidden) VALUES (1, ?1, ?2)
               ON CONFLICT DO UPDATE SET max_mb = excluded.max_mb, hidden = excluded.hidden";
    connection.execute(sql, params![max_mb, serde_json::to_string(hidden)?])?;
    Ok(())
}

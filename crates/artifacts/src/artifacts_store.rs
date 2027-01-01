use std::str::FromStr;

use huxflux_kernel::{AgentId, ArtifactId, CommentId, Error, ProjectId, Result};
use huxflux_policy::Subject;
use rusqlite::{Connection, Params, Row, params, types::Type};
use serde::de::DeserializeOwned;

use crate::{
    artifacts_model::{Artifact, Comment, Origin, Version},
    artifacts_visitor::Visitor,
};

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

pub(crate) fn id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    row.get::<_, String>(column)?.parse().map_err(broken)
}

pub(crate) fn maybe_id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(column)?;
    text.map(|text| text.parse().map_err(broken)).transpose()
}

pub(crate) fn json<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(column)?;
    text.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)
}

const ORIGINS: [(Origin, &str); 3] =
    [(Origin::Here, "here"), (Origin::Received, "received"), (Origin::Elsewhere, "elsewhere")];

fn origin(row: &Row<'_>) -> rusqlite::Result<Origin> {
    let text: String = row.get("origin")?;
    let known = ORIGINS.into_iter().find(|(_, name)| *name == text);
    known.map(|(origin, _)| origin).ok_or_else(|| broken(std::io::Error::other("an unknown origin")))
}

pub(crate) fn many<T>(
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
    Ok(Artifact {
        id: id(row, "id")?,
        number: row.get("number")?,
        kind: row.get("kind")?,
        title: row.get("title")?,
        agent: maybe_id(row, "agent")?,
        project: maybe_id(row, "project")?,
        origin: origin(row)?,
        agents: json(row, "agents")?.unwrap_or_default(),
        pushed_by: maybe_id(row, "pushed_by")?,
        home_agents: json(row, "home_agents")?,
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
        made_by: maybe_id(row, "made_by")?,
        by: json(row, "author")?,
        copied: row.get("copied")?,
        deleted: row.get("deleted")?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

fn comment_row(row: &Row<'_>) -> rusqlite::Result<Comment> {
    Ok(Comment {
        id: id(row, "id")?,
        version: row.get("version")?,
        place: json(row, "place")?,
        text: row.get("text")?,
        by: json(row, "author")?,
        resolved: row.get("resolved")?,
        created_at_ms: row.get("created_at_ms")?,
        edited_at_ms: row.get("edited_at_ms")?,
        sent_at_ms: row.get("sent_at_ms")?,
    })
}

pub(crate) fn artifact(connection: &Connection, id: ArtifactId) -> Result<Option<Artifact>> {
    Ok(many(connection, "SELECT * FROM artifacts WHERE id = ?1", [id.to_string()], artifact_row)?.pop())
}

pub(crate) fn artifact_with_number(connection: &Connection, number: u32) -> Result<Option<Artifact>> {
    Ok(many(connection, "SELECT * FROM artifacts WHERE number = ?1", [number], artifact_row)?.pop())
}

/// The newest first.
pub(crate) fn artifacts(
    connection: &Connection,
    agent: Option<AgentId>,
    project: Option<ProjectId>,
    before: Option<u32>,
    limit: u32,
) -> Result<Vec<Artifact>> {
    let sql = "SELECT * FROM artifacts WHERE (?1 IS NULL OR agent = ?1) AND (?2 IS NULL OR project = ?2)
               AND (?3 IS NULL OR number < ?3) ORDER BY number DESC LIMIT ?4";
    let (agent, project) = (agent.map(|id| id.to_string()), project.map(|id| id.to_string()));
    many(connection, sql, params![agent, project, before, limit], artifact_row)
}

/// What agents made in this one's project, and what the user gave it. The newest first.
pub(crate) fn within_reach(
    connection: &Connection,
    own: Subject,
    before: Option<u32>,
    limit: u32,
) -> Result<Vec<Artifact>> {
    let sql = "SELECT * FROM artifacts WHERE (agent = ?1 OR (project = ?2 AND agent IS NOT NULL)
                   OR id IN (SELECT artifact FROM artifacts_given WHERE receiver IN (?1, ?2)))
               AND (?3 IS NULL OR number < ?3) ORDER BY number DESC LIMIT ?4";
    let (agent, project) = (own.agent.to_string(), own.project.map(|id| id.to_string()));
    many(connection, sql, params![agent, project, before, limit], artifact_row)
}

pub(crate) fn count_of(connection: &Connection, agent: AgentId) -> Result<u32> {
    let sql = "SELECT count(*) FROM artifacts WHERE agent = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([agent.to_string()], |row| row.get(0))?)
}

pub(crate) fn newest_of(connection: &Connection, agent: AgentId) -> Result<Option<Artifact>> {
    let sql = "SELECT * FROM artifacts WHERE agent = ?1 ORDER BY number DESC LIMIT 1";
    Ok(many(connection, sql, [agent.to_string()], artifact_row)?.pop())
}

/// Makes a request that is sent again have the same result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Key {
    pub(crate) key: String,
    /// What the first request was about.
    pub(crate) is_for: String,
}

/// Also for something that this one can't see, so it doesn't say what it was.
pub(crate) fn key_reused() -> Error {
    Error::invalid("key_reused", "Use a new Idempotency-Key. This one was for something else.")
}

/// Returns its number.
pub(crate) fn add(connection: &Connection, new: &Artifact, key: Option<&Key>) -> Result<u32> {
    let sql = "INSERT INTO artifacts (id, agent, project, kind, title, version, created_at_ms, updated_at_ms,
                   origin, agents, home_agents, key, key_for, pushed_by)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9, ?10, ?11, ?12, ?13) RETURNING number";
    let origin = ORIGINS.into_iter().find(|(known, _)| *known == new.origin).map(|(_, name)| name);
    let values = params![
        new.id.to_string(),
        new.agent.map(|agent| agent.to_string()),
        new.project.map(|project| project.to_string()),
        new.kind,
        new.title,
        new.version,
        new.created_at_ms,
        origin,
        serde_json::to_string(&new.agents)?,
        new.home_agents.as_ref().map(serde_json::to_string).transpose()?,
        key.map(|key| &key.key),
        key.map(|key| &key.is_for),
        new.pushed_by.map(|key| key.to_string()),
    ];
    Ok(connection.prepare_cached(sql)?.query_row(values, |row| row.get(0))?)
}

pub(crate) fn set_newest(connection: &Connection, artifact: &Artifact) -> Result<()> {
    let sql = "UPDATE artifacts SET title = ?2, version = ?3, updated_at_ms = ?4 WHERE id = ?1";
    let Artifact { id, title, version, updated_at_ms, .. } = artifact;
    connection.execute(sql, params![id.to_string(), title, version, updated_at_ms])?;
    Ok(())
}

/// With what its first request was about.
pub(crate) fn with_key(connection: &Connection, key: &str) -> Result<Option<(Artifact, String)>> {
    let read = |row: &Row<'_>| Ok((artifact_row(row)?, row.get("key_for")?));
    Ok(many(connection, "SELECT * FROM artifacts WHERE key = ?1", [key], read)?.pop())
}

/// What this one may see, the most recently changed first. Not the copies of what has another home.
pub(crate) fn shared(
    connection: &Connection,
    visitor: &Visitor,
    (space, only): (Option<&str>, Option<&str>),
    before: Option<(i64, u32)>,
    limit: usize,
) -> Result<Vec<Artifact>> {
    let sql = "SELECT * FROM artifacts WHERE origin <> 'elsewhere'
               AND (?1 IS NULL OR coalesce(project, 'general') = ?1) AND (NOT ?2 OR agents <> '[]' OR pushed_by = ?6)
               AND (?3 IS NULL OR (updated_at_ms, number) < (?3, ?4))
               AND (?7 IS NULL OR id IN (SELECT value FROM json_each(?7)))
               ORDER BY updated_at_ms DESC, number DESC LIMIT ?5";
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let (at_ms, number) = before.unzip();
    let system = visitor.system.map(|key| key.to_string());
    let values = params![space, visitor.is_agent(), at_ms, number, limit, system, only];
    many(connection, sql, values, artifact_row)
}

pub(crate) fn add_version(
    connection: &Connection,
    artifact: ArtifactId,
    version: &Version,
    manifest: &str,
) -> Result<()> {
    let sql =
        "INSERT INTO artifacts_versions (artifact, number, hash, manifest, size, made_by, created_at_ms, author,
                   copied)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
    let Version { number, hash, size, made_by, by, created_at_ms, copied, .. } = version;
    let (artifact, made_by) = (artifact.to_string(), made_by.map(|agent| agent.to_string()));
    let by = by.as_ref().map(serde_json::to_string).transpose()?;
    let values = params![artifact, number, hash, manifest, size, made_by, created_at_ms, by, copied];
    connection.execute(sql, values)?;
    Ok(())
}

/// The oldest first.
pub(crate) fn versions(connection: &Connection, artifact: ArtifactId) -> Result<Vec<Version>> {
    let sql =
        "SELECT number, hash, size, made_by, author, copied, deleted, created_at_ms FROM artifacts_versions
               WHERE artifact = ?1 ORDER BY number";
    many(connection, sql, [artifact.to_string()], version_row)
}

/// The newest one that is there, of those that agents of this hub made, those from elsewhere, or both.
pub(crate) fn newest(
    connection: &Connection,
    id: ArtifactId,
    own: bool,
    foreign: bool,
) -> Result<Option<u32>> {
    let sql = "SELECT max(number) FROM artifacts_versions WHERE artifact = ?1 AND NOT deleted
               AND CASE WHEN made_by IS NULL THEN ?3 ELSE ?2 END";
    let values = params![id.to_string(), own, foreign];
    Ok(connection.prepare_cached(sql)?.query_row(values, |row| row.get(0))?)
}

/// The newest one with this hash.
pub(crate) fn number_of(connection: &Connection, id: ArtifactId, hash: &str) -> Result<Option<u32>> {
    let sql = "SELECT max(number) FROM artifacts_versions WHERE artifact = ?1 AND hash = ?2 AND NOT deleted";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string(), hash.into()], |row| row.get(0))?)
}

pub(crate) fn is_deleted(connection: &Connection, id: ArtifactId, hash: &str) -> Result<bool> {
    let sql =
        "SELECT EXISTS (SELECT 1 FROM artifacts_versions WHERE artifact = ?1 AND hash = ?2 AND deleted = 1)";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string(), hash.into()], |row| row.get(0))?)
}

/// Whether the newest version of any artifact has a page that saves something.
pub(crate) fn any_saves(connection: &Connection) -> Result<bool> {
    // Most don't, and looking for a text is much faster than reading it all.
    let sql = "SELECT EXISTS (SELECT 1 FROM artifacts a
        JOIN artifacts_versions v ON v.artifact = a.id AND v.number = a.version
        WHERE instr(v.manifest, '\"data\":') > 0 AND json_extract(v.manifest, '$.data') IS NOT NULL)";
    Ok(connection.prepare_cached(sql)?.query_row([], |row| row.get(0))?)
}

/// Those whose manifest has this text in it.
pub(crate) fn naming(connection: &Connection, id: ArtifactId, text: &str) -> Result<Vec<u32>> {
    let sql = "SELECT number FROM artifacts_versions WHERE artifact = ?1 AND instr(manifest, ?2) > 0";
    many(connection, sql, [id.to_string(), text.into()], |row| row.get(0))
}

/// Everything about it goes, except for its place in the history.
pub(crate) fn delete_version(connection: &Connection, id: ArtifactId, hash: &str) -> Result<()> {
    let sql = "UPDATE artifacts_versions SET deleted = 1, manifest = '', size = 0
               WHERE artifact = ?1 AND hash = ?2";
    connection.execute(sql, [id.to_string(), hash.into()])?;
    Ok(())
}

/// Like a deleted one, but it can come back.
pub(crate) fn forget_version(connection: &Connection, id: ArtifactId, number: u32) -> Result<()> {
    let sql = "UPDATE artifacts_versions SET deleted = 2, manifest = '', size = 0
               WHERE artifact = ?1 AND number = ?2";
    connection.execute(sql, params![id.to_string(), number])?;
    Ok(())
}

/// Also counts those that were deleted, so that no number means two things.
pub(crate) fn next_number(connection: &Connection, id: ArtifactId) -> Result<u32> {
    let sql = "SELECT coalesce(max(number), 0) + 1 FROM artifacts_versions WHERE artifact = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], |row| row.get(0))?)
}

/// The hash and the exact bytes.
pub(crate) fn manifest(
    connection: &Connection,
    artifact: ArtifactId,
    number: u32,
) -> Result<Option<(String, String)>> {
    let sql = "SELECT hash, manifest FROM artifacts_versions
               WHERE artifact = ?1 AND number = ?2 AND NOT deleted";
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
               WHERE v.made_by = ?1 AND v.created_at_ms >= ?2 AND NOT v.deleted GROUP BY a.number ORDER BY a.number";
    let read = |row: &Row<'_>| Ok((artifact_row(row)?, row.get("made")?));
    many(connection, sql, params![agent.to_string(), since_ms], read)
}

pub(crate) fn add_comment(
    connection: &Connection,
    artifact: ArtifactId,
    comment: &Comment,
    key: Option<&Key>,
) -> Result<()> {
    let sql =
        "INSERT INTO artifacts_comments (id, artifact, version, place, text, created_at_ms, author, key, key_for)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
    let place = comment.place.as_ref().map(serde_json::to_string).transpose()?;
    let by = comment.by.as_ref().map(serde_json::to_string).transpose()?;
    let Comment { id, version, text, created_at_ms, .. } = comment;
    let (id, artifact) = (id.to_string(), artifact.to_string());
    let (key, is_for) = key.map(|key| (&key.key, &key.is_for)).unzip();
    connection.execute(sql, params![id, artifact, version, place, text, created_at_ms, by, key, is_for])?;
    Ok(())
}

/// With what its request was about.
pub(crate) fn comment_with_key(
    connection: &Connection,
    artifact: ArtifactId,
    key: &str,
) -> Result<Option<(Comment, String)>> {
    let sql = "SELECT * FROM artifacts_comments WHERE artifact = ?1 AND key = ?2";
    let read =
        |row: &Row<'_>| Ok((comment_row(row)?, row.get::<_, Option<_>>("key_for")?.unwrap_or_default()));
    Ok(many(connection, sql, [artifact.to_string(), key.into()], read)?.pop())
}

pub(crate) fn change_comment(connection: &Connection, comment: &Comment) -> Result<()> {
    let sql = "UPDATE artifacts_comments SET text = ?2, edited_at_ms = ?3, resolved = ?4 WHERE id = ?1";
    let Comment { id, text, edited_at_ms, resolved, .. } = comment;
    connection.execute(sql, params![id.to_string(), text, edited_at_ms, resolved])?;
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

pub(crate) fn mark_sent(connection: &Connection, comments: &[Comment], now_ms: i64) -> Result<()> {
    let mut mark =
        connection.prepare_cached("UPDATE artifacts_comments SET sent_at_ms = ?2 WHERE id = ?1")?;
    for comment in comments {
        mark.execute(params![comment.id.to_string(), now_ms])?;
    }
    Ok(())
}

use std::str::FromStr;

use huxflux_kernel::{AgentId, EntryId, MergeId, ProjectId, Result, TaskId};
use huxflux_policy::Preset;
use rusqlite::{Connection, OptionalExtension, Params, Row, params, types::Type};

use crate::{
    projects_model::{ProjectMerge, ProjectMergeState, ProjectRecord, ProjectState},
    projects_reached::Reached,
};

/// Failed merges that are still shown.
const SHOWN: u32 = 20;

/// Something the leader has to know, and hasn't received.
#[derive(Clone, Debug)]
pub(crate) struct News {
    pub(crate) id: i64,
    pub(crate) text: String,
    pub(crate) urgency: Urgency,
}

/// When the leader hears about something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Urgency {
    /// With the next message that is worth a turn.
    WithOthers,
    /// As soon as it can start something, or nobody works any more.
    IfUseful,
    /// As soon as it has time.
    Now,
}

impl Urgency {
    pub(crate) const fn wakes(self) -> bool {
        !matches!(self, Self::WithOthers)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MergeRecord {
    pub(crate) id: i64,
    pub(crate) project: ProjectId,
    pub(crate) merge: ProjectMerge,
}

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    row.get::<_, String>(column)?.parse().map_err(broken)
}

fn one_of<T: Copy>(text: &str, all: &[T], name: fn(T) -> &'static str) -> rusqlite::Result<T> {
    let unknown = || broken(std::io::Error::other(format!("unknown value {text}")));
    all.iter().copied().find(|value| name(*value) == text).ok_or_else(unknown)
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

fn project_row(row: &Row<'_>) -> rusqlite::Result<ProjectRecord> {
    let preset: Option<String> = row.get("preset")?;
    let proposal: Option<String> = row.get("proposal")?;
    Ok(ProjectRecord {
        id: id(row, "id")?,
        name: row.get("name")?,
        goal: row.get("goal")?,
        link: row.get("link")?,
        state: one_of(&row.get::<_, String>("state")?, &ProjectState::ALL, ProjectState::as_str)?,
        leader: id(row, "leader")?,
        workers: row.get("workers")?,
        tokens: row.get("tokens")?,
        preset: preset.map(|text| one_of(&text, Preset::ALL, Preset::as_str)).transpose()?,
        proposal: proposal.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)?,
        proposed_at_ms: row.get("proposed_at_ms")?,
        warned: row.get("warned")?,
        reached: match row.get("reached_at_ms")? {
            Some(at_ms) => Some(Reached { at_ms, is_seen: row.get("reached_seen")? }),
            None => None,
        },
        pinned_at_ms: row.get("pinned_at_ms")?,
        created_by: row.get("created_by")?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

pub(crate) fn project(connection: &Connection, id: ProjectId) -> Result<Option<ProjectRecord>> {
    Ok(many(connection, "SELECT * FROM projects WHERE id = ?1", [id.to_string()], project_row)?.pop())
}

pub(crate) fn projects(connection: &Connection) -> Result<Vec<ProjectRecord>> {
    many(connection, "SELECT * FROM projects ORDER BY id DESC", [], project_row)
}

/// Those with news that is worth a turn and not on its way yet.
pub(crate) fn projects_with_news(connection: &Connection) -> Result<Vec<ProjectRecord>> {
    let sql = "SELECT * FROM projects WHERE id IN
               (SELECT project FROM projects_news WHERE wakes AND message IS NULL)";
    many(connection, sql, [], project_row)
}

pub(crate) fn save_project(connection: &Connection, project: &ProjectRecord) -> Result<()> {
    let proposal = project.proposal.as_ref().map(serde_json::to_string).transpose()?;
    connection
        .prepare_cached(
            "INSERT INTO projects (id, name, goal, state, leader, workers, tokens, preset, proposal, warned,
                 created_by, created_at_ms, proposed_at_ms, reached_at_ms, reached_seen, link, pinned_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT (id) DO UPDATE SET name = ?2, goal = ?3, state = ?4, leader = ?5, workers = ?6,
                 tokens = ?7, preset = ?8, proposal = ?9, warned = ?10, proposed_at_ms = ?13,
                 reached_at_ms = ?14, reached_seen = ?15, link = ?16, pinned_at_ms = ?17",
        )?
        .execute(params![
            project.id.to_string(),
            project.name,
            project.goal,
            project.state.as_str(),
            project.leader.to_string(),
            project.workers,
            project.tokens,
            project.preset.map(Preset::as_str),
            proposal,
            project.warned,
            project.created_by,
            project.created_at_ms,
            project.proposed_at_ms,
            project.reached.map(|reached| reached.at_ms),
            project.reached.is_some_and(|reached| reached.is_seen),
            project.link,
            project.pinned_at_ms,
        ])?;
    Ok(())
}

pub(crate) fn save_warned(connection: &Connection, id: ProjectId, tokens: u64) -> Result<()> {
    connection.execute("UPDATE projects SET warned = ?2 WHERE id = ?1", params![id.to_string(), tokens])?;
    Ok(())
}

/// Replaces what hasn't been sent yet about the same thing.
pub(crate) fn add_news(
    connection: &Connection,
    project: ProjectId,
    about: &str,
    text: &str,
    urgency: Urgency,
) -> Result<()> {
    forget_news(connection, project, about)?;
    connection.execute(
        "INSERT INTO projects_news (project, about, text, wakes, can_wait) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![project.to_string(), about, text, urgency.wakes(), urgency == Urgency::IfUseful],
    )?;
    Ok(())
}

pub(crate) fn forget_news(connection: &Connection, project: ProjectId, about: &str) -> Result<()> {
    connection.execute(
        "DELETE FROM projects_news WHERE project = ?1 AND about = ?2 AND message IS NULL",
        [&project.to_string(), about],
    )?;
    Ok(())
}

pub(crate) fn unsent_news(connection: &Connection, project: ProjectId) -> Result<Vec<News>> {
    let sql = "SELECT * FROM projects_news WHERE project = ?1 AND message IS NULL ORDER BY id";
    let read = |row: &Row<'_>| {
        let urgency = match (row.get("wakes")?, row.get("can_wait")?) {
            (false, _) => Urgency::WithOthers,
            (true, true) => Urgency::IfUseful,
            (true, false) => Urgency::Now,
        };
        Ok(News { id: row.get("id")?, text: row.get("text")?, urgency })
    };
    many(connection, sql, [project.to_string()], read)
}

pub(crate) fn news_sent(connection: &Connection, news: &[News], message: EntryId) -> Result<()> {
    let mut query = connection.prepare_cached("UPDATE projects_news SET message = ?2 WHERE id = ?1")?;
    for one in news {
        query.execute(params![one.id, message.to_string()])?;
    }
    Ok(())
}

pub(crate) fn news_received(connection: &Connection, message: &str) -> Result<()> {
    connection.execute("DELETE FROM projects_news WHERE message = ?1", [message])?;
    Ok(())
}

/// Newer news about the same thing stays. This goes along with the next, or with none if `wakes` is false.
pub(crate) fn take_back_news(connection: &Connection, message: &str, wakes: bool) -> Result<()> {
    connection.execute(
        "DELETE FROM projects_news WHERE message = ?1 AND EXISTS (SELECT 1 FROM projects_news AS newer
             WHERE newer.project = projects_news.project AND newer.about = projects_news.about
             AND newer.message IS NULL)",
        [message],
    )?;
    connection.execute(
        "UPDATE OR REPLACE projects_news SET message = NULL, wakes = ?2 WHERE message = ?1",
        params![message, wakes],
    )?;
    Ok(())
}

/// The messages with news that the leader hasn't received yet.
pub(crate) fn messages_on_their_way(connection: &Connection, project: ProjectId) -> Result<Vec<EntryId>> {
    let sql = "SELECT DISTINCT message FROM projects_news WHERE project = ?1 AND message IS NOT NULL";
    many(connection, sql, [project.to_string()], |row| id(row, "message"))
}

fn merge_row(row: &Row<'_>) -> rusqlite::Result<MergeRecord> {
    let task: Option<String> = row.get("task")?;
    let state: String = row.get("state")?;
    Ok(MergeRecord {
        id: row.get("id")?,
        project: id(row, "project")?,
        merge: ProjectMerge {
            task: task.map(|text| text.parse()).transpose().map_err(broken)?,
            workspace: id(row, "workspace")?,
            repository: id(row, "repository")?,
            revision: row.get("revision")?,
            line: row.get("line")?,
            state: one_of(&state, &ProjectMergeState::ALL, ProjectMergeState::as_str)?,
            problem: row.get("problem")?,
        },
    })
}

/// In the order in which they are merged.
pub(crate) fn open_merges(connection: &Connection, project: ProjectId) -> Result<Vec<MergeRecord>> {
    let sql = "SELECT * FROM projects_merges WHERE project = ?1
               AND state IN ('waiting', 'merging', 'returning') ORDER BY id";
    many(connection, sql, [project.to_string()], merge_row)
}

pub(crate) fn failed_merges(connection: &Connection, project: ProjectId) -> Result<Vec<MergeRecord>> {
    // Newer work on the same task takes its place.
    let sql = "SELECT * FROM projects_merges AS this WHERE project = ?1 AND state = 'not_merged'
               AND NOT EXISTS (SELECT 1 FROM projects_merges AS newer WHERE newer.task = this.task
                   AND newer.id > this.id)
               ORDER BY id DESC LIMIT ?2";
    many(connection, sql, params![project.to_string(), SHOWN], merge_row)
}

pub(crate) fn merge_started_as(connection: &Connection, merge: &str) -> Result<Option<MergeRecord>> {
    let sql = "SELECT * FROM projects_merges WHERE merge = ?1 AND state = 'merging'";
    Ok(many(connection, sql, [merge], merge_row)?.pop())
}

pub(crate) fn merge(connection: &Connection, id: i64) -> Result<Option<MergeRecord>> {
    Ok(many(connection, "SELECT * FROM projects_merges WHERE id = ?1", [id], merge_row)?.pop())
}

/// Whether a merge of this work was ever added, however it ended.
pub(crate) fn knows_merge(connection: &Connection, project: ProjectId, merge: &ProjectMerge) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM projects_merges WHERE project = ?1 AND workspace = ?2
               AND revision = ?3)";
    let same = params![project.to_string(), merge.workspace.to_string(), merge.revision];
    Ok(connection.prepare_cached(sql)?.query_row(same, |row| row.get(0))?)
}

/// Returns it as it is if the same work was already added, unless that didn't work out.
pub(crate) fn add_merge(
    connection: &Connection,
    project: ProjectId,
    merge: &ProjectMerge,
) -> Result<MergeRecord> {
    let ProjectMerge { task, workspace, repository, revision, line, state, .. } = merge;
    let (project, workspace) = (project.to_string(), workspace.to_string());
    let same = params![project, workspace, revision, line];
    connection.execute(
        "DELETE FROM projects_merges WHERE project = ?1 AND workspace = ?2 AND revision = ?3 AND line = ?4
         AND state = 'not_merged'",
        same,
    )?;
    connection.execute(
        "INSERT INTO projects_merges (project, workspace, revision, line, task, repository, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT DO NOTHING",
        params![
            project,
            workspace,
            revision,
            line,
            task.map(|id: TaskId| id.to_string()),
            repository.to_string(),
            state.as_str()
        ],
    )?;
    let sql = "SELECT * FROM projects_merges WHERE project = ?1 AND workspace = ?2 AND revision = ?3
               AND line = ?4";
    Ok(connection.prepare_cached(sql)?.query_row(same, merge_row)?)
}

pub(crate) fn save_merge(
    connection: &Connection,
    id: i64,
    state: ProjectMergeState,
    problem: Option<&str>,
) -> Result<()> {
    connection.execute(
        "UPDATE projects_merges SET state = ?2, problem = ?3 WHERE id = ?1",
        params![id, state.as_str(), problem],
    )?;
    Ok(())
}

pub(crate) fn merge_started(connection: &Connection, id: i64, merge: MergeId) -> Result<()> {
    connection.execute(
        "UPDATE projects_merges SET state = 'merging', merge = ?2 WHERE id = ?1",
        params![id, merge.to_string()],
    )?;
    Ok(())
}

pub(crate) fn forget_merge(connection: &Connection, id: i64) -> Result<()> {
    connection.execute("DELETE FROM projects_merges WHERE id = ?1", [id])?;
    Ok(())
}

pub(crate) fn seen(connection: &Connection) -> Result<u64> {
    let sql = "SELECT seq FROM projects_seen";
    Ok(connection.prepare_cached(sql)?.query_row([], |row| row.get(0)).optional()?.unwrap_or(0))
}

pub(crate) fn save_seen(connection: &Connection, seq: u64) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT INTO projects_seen (only, seq) VALUES (1, ?1) ON CONFLICT DO UPDATE SET seq = ?1",
        )?
        .execute([seq])?;
    Ok(())
}

/// The project that the agent leads.
pub(crate) fn led_by(connection: &Connection, leader: AgentId) -> Result<Option<ProjectRecord>> {
    let sql = "SELECT * FROM projects WHERE leader = ?1";
    Ok(many(connection, sql, [leader.to_string()], project_row)?.pop())
}

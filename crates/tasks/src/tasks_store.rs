use std::{collections::BTreeSet, str::FromStr};

use huxflux_kernel::{AgentId, ChangeId, CommandId, MachineId, ProjectId, Result, TaskId, WorkspaceId};
use rusqlite::{Connection, OptionalExtension, Params, Row, params, types::Type};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::{
    tasks_checks::{Check, CheckState},
    tasks_flow::HUB,
    tasks_history::can_undo,
    tasks_model::{Comment, Fields, Gate, TaskEdit, TaskRecord},
    tasks_state::Stage,
};

/// A check and what the hub needs to handle its result.
#[derive(Clone, Debug)]
pub(crate) struct CheckRecord {
    pub(crate) task: TaskId,
    pub(crate) workspace: WorkspaceId,
    pub(crate) machine: MachineId,
    pub(crate) command: CommandId,
    pub(crate) gates: Vec<Gate>,
    pub(crate) check: Check,
}

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(text: &str) -> rusqlite::Result<T> {
    text.parse().map_err(broken)
}

fn optional<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<Option<T>> {
    row.get::<_, Option<String>>(column)?.map(|text| id(&text)).transpose()
}

fn json<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(column)?).map_err(broken)
}

fn one_of<T: Copy>(text: &str, all: &[T], name: fn(T) -> &'static str) -> rusqlite::Result<T> {
    let unknown = || broken(std::io::Error::other(format!("unknown value {text}")));
    all.iter().copied().find(|value| name(*value) == text).ok_or_else(unknown)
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

pub(crate) fn task_row(row: &Row<'_>) -> rusqlite::Result<TaskRecord> {
    let blocked: Option<String> = row.get("blocked")?;
    let choice: Option<String> = row.get("choice")?;
    let needs: Option<String> = row.get("needs")?;
    let issue: Option<String> = row.get("issue")?;
    Ok(TaskRecord {
        id: id(&row.get::<_, String>("id")?)?,
        number: row.get("number")?,
        project: optional(row, "project")?,
        created_by: row.get("created_by")?,
        created_at_ms: row.get("created_at_ms")?,
        issue: issue.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)?,
        fields: Fields {
            title: row.get("title")?,
            text: row.get("text")?,
            repository: optional(row, "repository")?,
            choice: choice.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)?,
            depends_on: needs
                .iter()
                .flat_map(|all| all.split(','))
                .map(id)
                .collect::<rusqlite::Result<_>>()?,
            gates: json(row, "gates")?,
            stage: one_of(&row.get::<_, String>("stage")?, &Stage::ALL, Stage::as_str)?,
            worker: optional(row, "worker")?,
            blocked: blocked.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)?,
        },
    })
}

pub(crate) const TASK: &str =
    "SELECT t.*, (SELECT group_concat(d.needs) FROM tasks_dependencies d WHERE d.task = t.id) AS needs
     FROM tasks t";

pub(crate) fn task(connection: &Connection, id: TaskId) -> Result<Option<TaskRecord>> {
    let sql = format!("{TASK} WHERE t.id = ?1");
    Ok(many(connection, &sql, [id.to_string()], task_row)?.pop())
}

pub(crate) fn task_with_number(connection: &Connection, number: u32) -> Result<Option<TaskRecord>> {
    Ok(many(connection, &format!("{TASK} WHERE t.number = ?1"), [number], task_row)?.pop())
}

/// The one task that the agent works on now.
pub(crate) fn task_of(connection: &Connection, worker: AgentId) -> Result<Option<TaskRecord>> {
    let sql = format!("{TASK} WHERE t.worker = ?1 AND t.stage IN ('working', 'blocked', 'checking')");
    Ok(many(connection, &sql, [worker.to_string()], task_row)?.pop())
}

pub(crate) fn unfinished(connection: &Connection) -> Result<Vec<TaskRecord>> {
    let sql = format!("{TASK} WHERE t.stage NOT IN ('done', 'closed') ORDER BY t.position, t.number");
    many(connection, &sql, [], task_row)
}

/// The newest first.
pub(crate) fn finished(connection: &Connection, before: Option<u32>, limit: u32) -> Result<Vec<TaskRecord>> {
    let sql = format!(
        "{TASK} WHERE t.stage IN ('done', 'closed') AND (?1 IS NULL OR t.number < ?1)
         ORDER BY t.number DESC LIMIT ?2"
    );
    many(connection, &sql, params![before, limit], task_row)
}

pub(crate) fn has_done_tasks(connection: &Connection, project: ProjectId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM tasks WHERE project = ?1 AND stage = 'done')";
    Ok(connection.prepare_cached(sql)?.query_row([project.to_string()], |row| row.get(0))?)
}

/// Puts it at the end of the board, and returns its number.
pub(crate) fn add_task(connection: &Connection, task: &TaskRecord) -> Result<u32> {
    connection.execute(
        "INSERT INTO tasks (id, project, title, text, gates, stage, position, created_by, created_at_ms)
         VALUES (?1, ?2, '', '', '[]', 'open', (SELECT coalesce(max(position), 0) + 1 FROM tasks), ?3, ?4)",
        params![
            task.id.to_string(),
            task.project.map(|id| id.to_string()),
            task.created_by,
            task.created_at_ms
        ],
    )?;
    save_fields(connection, task)?;
    let sql = "SELECT number FROM tasks WHERE id = ?1";
    Ok(connection.query_row(sql, [task.id.to_string()], |row| row.get(0))?)
}

pub(crate) fn save_fields(connection: &Connection, task: &TaskRecord) -> Result<()> {
    let (id, fields) = (task.id.to_string(), &task.fields);
    connection.execute(
        "UPDATE tasks SET title = ?2, text = ?3, repository = ?4, gates = ?5, stage = ?6, worker = ?7,
         blocked = ?8, choice = ?9 WHERE id = ?1",
        params![
            id,
            fields.title,
            fields.text,
            fields.repository.map(|id| id.to_string()),
            serde_json::to_string(&fields.gates)?,
            fields.stage.as_str(),
            fields.worker.map(|id| id.to_string()),
            fields.blocked.as_ref().map(serde_json::to_string).transpose()?,
            fields.choice.as_ref().map(serde_json::to_string).transpose()?,
        ],
    )?;
    connection.execute("DELETE FROM tasks_dependencies WHERE task = ?1", [&id])?;
    for needs in &fields.depends_on {
        let sql = "INSERT INTO tasks_dependencies (task, needs) VALUES (?1, ?2)";
        connection.execute(sql, [&id, &needs.to_string()])?;
    }
    Ok(())
}

pub(crate) fn save_issue(connection: &Connection, task: &TaskRecord) -> Result<()> {
    let issue = task.issue.as_ref().map(serde_json::to_string).transpose()?;
    connection.execute("UPDATE tasks SET issue = ?2 WHERE id = ?1", params![task.id.to_string(), issue])?;
    Ok(())
}

pub(crate) fn task_with_issue(connection: &Connection, url: &str) -> Result<Option<TaskRecord>> {
    let sql = format!(
        "{TASK} WHERE t.issue IS NOT NULL AND json_extract(t.issue, '$.url') = ?1 ORDER BY t.number DESC LIMIT 1"
    );
    Ok(many(connection, &sql, [url], task_row)?.pop())
}

/// Moves a task right in front of another one.
pub(crate) fn move_before(connection: &Connection, task: TaskId, before: Option<TaskId>) -> Result<()> {
    let end = "SELECT coalesce(max(position), 0) + 1 FROM tasks";
    let Some(before) = before else {
        let sql = format!("UPDATE tasks SET position = ({end}) WHERE id = ?1");
        connection.execute(&sql, [task.to_string()])?;
        return Ok(());
    };
    let sql = "SELECT position FROM tasks WHERE id = ?1";
    let place: i64 = connection.query_row(sql, [before.to_string()], |row| row.get(0))?;
    connection.execute("UPDATE tasks SET position = position + 1 WHERE position >= ?1", [place])?;
    connection.execute("UPDATE tasks SET position = ?2 WHERE id = ?1", params![task.to_string(), place])?;
    Ok(())
}

pub(crate) fn dependents(connection: &Connection, id: TaskId) -> Result<Vec<TaskRecord>> {
    let sql =
        format!("{TASK} JOIN tasks_dependencies n ON n.task = t.id WHERE n.needs = ?1 ORDER BY t.number");
    many(connection, &sql, [id.to_string()], task_row)
}

/// What a task still waits for, and whether each of these was closed.
pub(crate) fn waits_for(connection: &Connection, id: TaskId) -> Result<Vec<(TaskId, bool)>> {
    let sql = "SELECT t.id, t.stage FROM tasks_dependencies d JOIN tasks t ON t.id = d.needs
               WHERE d.task = ?1 AND t.stage <> 'done'";
    let read =
        |row: &Row<'_>| Ok((self::id(&row.get::<_, String>(0)?)?, row.get::<_, String>(1)? == "closed"));
    many(connection, sql, [id.to_string()], read)
}

/// Whether `task` is among everything that `start` depends on, however far away.
pub(crate) fn is_needed_by(connection: &Connection, task: TaskId, start: &BTreeSet<TaskId>) -> Result<bool> {
    let sql = "WITH RECURSIVE all_needed (id) AS (
                   SELECT value FROM json_each(?2)
                   UNION SELECT d.needs FROM tasks_dependencies d JOIN all_needed a ON d.task = a.id
               ) SELECT EXISTS (SELECT 1 FROM all_needed WHERE id = ?1)";
    let start = serde_json::to_string(start)?;
    Ok(connection.query_row(sql, [task.to_string(), start], |row| row.get(0))?)
}

fn check_row(row: &Row<'_>) -> rusqlite::Result<CheckRecord> {
    Ok(CheckRecord {
        task: id(&row.get::<_, String>("task")?)?,
        workspace: id(&row.get::<_, String>("workspace")?)?,
        machine: id(&row.get::<_, String>("machine")?)?,
        command: id(&row.get::<_, String>("command")?)?,
        gates: json(row, "gates")?,
        check: Check {
            round: row.get("round")?,
            state: one_of(&row.get::<_, String>("state")?, &CheckState::ALL, CheckState::as_str)?,
            revision: row.get("revision")?,
            results: json(row, "results")?,
            artifacts: json(row, "artifacts")?,
            problem: row.get("problem")?,
            started_at_ms: row.get("started_at_ms")?,
        },
    })
}

pub(crate) fn save_check(connection: &Connection, record: &CheckRecord) -> Result<()> {
    let CheckRecord { task, workspace, machine, command, gates, check } = record;
    connection.execute(
        "INSERT INTO tasks_checks (task, round, workspace, machine, command, gates, state, revision, results,
             problem, started_at_ms, artifacts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT (task, round) DO UPDATE SET state = excluded.state, revision = excluded.revision,
             results = excluded.results, problem = excluded.problem, artifacts = excluded.artifacts",
        params![
            task.to_string(),
            check.round,
            workspace.to_string(),
            machine.to_string(),
            command.to_string(),
            serde_json::to_string(gates)?,
            check.state.as_str(),
            check.revision,
            serde_json::to_string(&check.results)?,
            check.problem,
            check.started_at_ms,
            serde_json::to_string(&check.artifacts)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn last_check(connection: &Connection, task: TaskId) -> Result<Option<CheckRecord>> {
    let sql = "SELECT * FROM tasks_checks WHERE task = ?1 ORDER BY round DESC LIMIT 1";
    Ok(many(connection, sql, [task.to_string()], check_row)?.pop())
}

pub(crate) fn check_started_by(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<CheckRecord>> {
    let sql = "SELECT * FROM tasks_checks WHERE command = ?1 AND machine = ?2";
    Ok(many(connection, sql, [command.to_string(), machine.to_string()], check_row)?.pop())
}

/// Newest first.
pub(crate) fn check_states(connection: &Connection, task: TaskId) -> Result<Vec<CheckState>> {
    let sql = "SELECT state FROM tasks_checks WHERE task = ?1 ORDER BY round DESC";
    let read = |row: &Row<'_>| one_of(&row.get::<_, String>("state")?, &CheckState::ALL, CheckState::as_str);
    many(connection, sql, [task.to_string()], read)
}

pub(crate) fn checks_of(
    connection: &Connection,
    workspace: WorkspaceId,
    revision: &str,
) -> Result<Vec<CheckRecord>> {
    let sql =
        "SELECT * FROM tasks_checks WHERE workspace = ?1 AND revision = ?2 ORDER BY started_at_ms, round";
    many(connection, sql, [&workspace.to_string(), revision], check_row)
}

pub(crate) fn add_comment(connection: &Connection, task: TaskId, comment: &Comment) -> Result<()> {
    connection.execute(
        "INSERT INTO tasks_comments (id, task, author, text, created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            comment.id.to_string(),
            task.to_string(),
            comment.author,
            comment.text,
            comment.created_at_ms
        ],
    )?;
    Ok(())
}

pub(crate) fn comments(connection: &Connection, task: TaskId) -> Result<Vec<Comment>> {
    let read = |row: &Row<'_>| {
        Ok(Comment {
            id: id(&row.get::<_, String>("id")?)?,
            author: row.get("author")?,
            text: row.get("text")?,
            created_at_ms: row.get("created_at_ms")?,
        })
    };
    many(connection, "SELECT * FROM tasks_comments WHERE task = ?1 ORDER BY id", [task.to_string()], read)
}

fn change_row(row: &Row<'_>) -> rusqlite::Result<TaskEdit> {
    let before: Map<String, Value> = json(row, "before")?;
    let made_by: String = row.get("made_by")?;
    Ok(TaskEdit {
        id: id(&row.get::<_, String>("id")?)?,
        can_undo: made_by != HUB && can_undo(&before),
        by: made_by,
        before,
        after: json(row, "after")?,
        at_ms: row.get("created_at_ms")?,
    })
}

pub(crate) fn add_change(connection: &Connection, task: TaskId, change: &TaskEdit) -> Result<()> {
    connection.execute(
        "INSERT INTO tasks_changes (id, task, made_by, before, after, created_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            change.id.to_string(),
            task.to_string(),
            change.by,
            serde_json::to_string(&change.before)?,
            serde_json::to_string(&change.after)?,
            change.at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn changes(connection: &Connection, task: TaskId) -> Result<Vec<TaskEdit>> {
    many(
        connection,
        "SELECT * FROM tasks_changes WHERE task = ?1 ORDER BY id",
        [task.to_string()],
        change_row,
    )
}

/// What the worker showed from here on counts: since it got the task, and after the user's last rejection.
pub(crate) fn shown_since_ms(connection: &Connection, task: TaskId, worker: AgentId) -> Result<Option<i64>> {
    let sql = "SELECT max(max(created_at_ms), coalesce((SELECT max(artifacts_rejected_at_ms) + 1
                                                        FROM tasks_checks WHERE task = ?1), 0))
               FROM tasks_changes WHERE task = ?1 AND after ->> 'worker' = ?2";
    Ok(connection.query_row(sql, [task.to_string(), worker.to_string()], |row| row.get(0))?)
}

pub(crate) fn reject_artifacts(connection: &Connection, task: TaskId, round: u32, at_ms: i64) -> Result<()> {
    let sql = "UPDATE tasks_checks SET artifacts_rejected_at_ms = ?3 WHERE task = ?1 AND round = ?2";
    connection.execute(sql, params![task.to_string(), round, at_ms])?;
    Ok(())
}

pub(crate) fn change(connection: &Connection, change: ChangeId) -> Result<Option<(TaskId, TaskEdit)>> {
    let sql = "SELECT * FROM tasks_changes WHERE id = ?1";
    let read = |row: &Row<'_>| Ok((id(&row.get::<_, String>("task")?)?, change_row(row)?));
    Ok(connection.query_row(sql, [change.to_string()], read).optional()?)
}

pub(crate) fn project_gates(connection: &Connection, project: ProjectId) -> Result<Vec<Gate>> {
    let sql = "SELECT gates FROM tasks_project_gates WHERE project = ?1";
    let gates = connection.query_row(sql, [project.to_string()], |row| json(row, "gates")).optional()?;
    Ok(gates.unwrap_or_default())
}

pub(crate) fn save_project_gates(connection: &Connection, project: ProjectId, gates: &[Gate]) -> Result<()> {
    connection.execute(
        "INSERT INTO tasks_project_gates (project, gates) VALUES (?1, ?2)
         ON CONFLICT DO UPDATE SET gates = ?2",
        [project.to_string(), serde_json::to_string(gates)?],
    )?;
    Ok(())
}

use std::collections::{BTreeMap, BTreeSet};

use huxflux_agents::{agent, is_active};
use huxflux_kernel::{AgentId, CommentId, ProjectId, RepositoryId, Result, TaskId, WorkspaceId};
use huxflux_policy::waiting_requests;
use huxflux_workspaces::workspace;
use rusqlite::Connection;

use crate::{
    tasks_attention::{Attention, WorkerNow, needs_attention},
    tasks_choice::{Confirmed, RepositoryChoice, Undecided},
    tasks_choice_store,
    tasks_flow::find,
    tasks_issue::{Progress, TaskIssue},
    tasks_model::{Comment, Gate, Task, TaskDetails, TaskRecord, Worker, task_not_found},
    tasks_state::{TaskState, state},
    tasks_store,
};

/// Which tasks to list. The default is all that aren't finished.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub project: Option<ProjectId>,
    pub repository: Option<RepositoryId>,
    pub needs_attention: bool,
}

/// All unfinished tasks, in the order of the board.
pub fn tasks(connection: &Connection, filter: &Filter) -> Result<Vec<Task>> {
    let asking = asking(connection)?;
    let mut found = Vec::new();
    for record in tasks_store::unfinished(connection)? {
        let wanted = filter.project.is_none_or(|project| record.project == Some(project))
            && filter.repository.is_none_or(|repository| record.fields.repository == Some(repository));
        if wanted {
            found.push(describe(connection, record, &asking)?);
        }
    }
    found.retain(|task| !filter.needs_attention || task.needs_attention.is_some());
    Ok(found)
}

/// Those that are done or closed, newest first. Pass the last `number` as `before` to load older ones.
pub fn finished_tasks(connection: &Connection, before: Option<u32>, limit: u32) -> Result<Vec<Task>> {
    let records = tasks_store::finished(connection, before, limit)?;
    records.into_iter().map(|record| describe(connection, record, &BTreeSet::new())).collect()
}

/// Whether something was done in the project. Tasks that were closed without a result don't count.
pub fn has_finished_work(connection: &Connection, project: ProjectId) -> Result<bool> {
    tasks_store::has_done_tasks(connection, project)
}

pub fn task(connection: &Connection, id: TaskId) -> Result<TaskDetails> {
    let record = find(connection, id)?;
    Ok(TaskDetails {
        text: record.fields.text.clone(),
        comments: tasks_store::comments(connection, id)?,
        changes: tasks_store::changes(connection, id)?,
        task: describe(connection, record, &asking(connection)?)?,
    })
}

/// Those for which the hub still has to look for a repository, oldest first.
pub fn undecided(connection: &Connection) -> Result<Vec<Undecided>> {
    tasks_choice_store::undecided(connection)
}

/// What the user chose for earlier tasks, newest first.
pub fn confirmed_repositories(connection: &Connection) -> Result<Vec<Confirmed>> {
    tasks_choice_store::confirmed_repositories(connection)
}

/// The unfinished task that the agent works on.
pub fn task_of(connection: &Connection, agent: AgentId) -> Result<Option<TaskId>> {
    Ok(tasks_store::task_of(connection, agent)?.map(|task| task.id))
}

/// Agents use numbers. A task of another project isn't found.
pub fn task_with_number(connection: &Connection, project: ProjectId, number: u32) -> Result<TaskId> {
    tasks_store::task_with_number(connection, number)?
        .filter(|task| task.project == Some(project))
        .map(|task| task.id)
        .ok_or_else(task_not_found)
}

/// What a task of this project has to pass if it has no gates of its own.
pub fn project_gates(connection: &Connection, project: ProjectId) -> Result<Vec<Gate>> {
    tasks_store::project_gates(connection, project)
}

/// The names of the gates that passed for exactly this work, as the policy needs them.
pub fn passed_gates(connection: &Connection, workspace: WorkspaceId, revision: &str) -> Result<Vec<String>> {
    // The newest result of each gate counts.
    let mut results = BTreeMap::new();
    for record in tasks_store::checks_of(connection, workspace, revision)? {
        results.extend(record.check.results.into_iter().map(|result| (result.name, result.passed)));
    }
    Ok(results.into_iter().filter(|(_, passed)| *passed).map(|(name, _)| name).collect())
}

/// What an issue tracker has to know about a task.
#[derive(Clone, Debug)]
pub struct TaskNow {
    pub progress: Progress,
    pub worker: Option<AgentId>,
    pub issue: TaskIssue,
}

pub fn task_now(connection: &Connection, id: TaskId) -> Result<TaskNow> {
    let record = find(connection, id)?;
    Ok(TaskNow {
        progress: Progress::of(record.fields.stage),
        worker: record.fields.worker,
        issue: record.issue.unwrap_or_default(),
    })
}

/// The newest task for the issue at this address, also if they aren't linked any more.
pub fn task_with_issue(connection: &Connection, url: &str) -> Result<Option<TaskId>> {
    Ok(tasks_store::task_with_issue(connection, url)?.map(|task| task.id))
}

/// Oldest first.
pub fn comments_after(
    connection: &Connection,
    task: TaskId,
    after: Option<CommentId>,
) -> Result<Vec<Comment>> {
    let mut comments = tasks_store::comments(connection, task)?;
    comments.retain(|comment| after.is_none_or(|after| comment.id > after));
    Ok(comments)
}

/// Agents that wait for the user's permission.
pub(crate) fn asking(connection: &Connection) -> Result<BTreeSet<AgentId>> {
    Ok(waiting_requests(connection)?.into_iter().map(|request| request.agent).collect())
}

pub(crate) fn describe(
    connection: &Connection,
    record: TaskRecord,
    asking: &BTreeSet<AgentId>,
) -> Result<Task> {
    let waits_for = tasks_store::waits_for(connection, record.id)?;
    let never_ready = waits_for.iter().any(|(_, closed)| *closed);
    let state = state(record.fields.stage, !waits_for.is_empty());
    let check = tasks_store::last_check(connection, record.id)?.map(|record| record.check);
    let worker = record.fields.worker.map(|id| worker(connection, id)).transpose()?;
    let now = worker.as_ref().map(|worker| WorkerNow {
        activity: worker.activity,
        asks_permission: asking.contains(&worker.agent),
    });
    // In a project, its leader chooses.
    let asks = record.project.is_none() && matches!(record.fields.choice, Some(RepositoryChoice::Ask { .. }));
    let is_over = record.fields.stage.is_active() && record.issue.as_ref().is_some_and(TaskIssue::is_over);
    let blocked = record.fields.blocked;
    let checked = check.as_ref().map(|check| check.state);
    Ok(Task {
        id: record.id,
        number: record.number,
        title: record.fields.title,
        project: record.project,
        repository: record.fields.repository,
        repository_choice: record.fields.choice,
        issue: record.issue,
        state,
        // First, because it decides whether anything else still matters.
        needs_attention: is_over
            .then_some(Attention::IssueOver)
            .or_else(|| needs_attention(state, blocked.as_ref(), checked, now, never_ready, asks)),
        blocked,
        worker,
        depends_on: record.fields.depends_on,
        waits_for: match state {
            TaskState::Planned => waits_for.into_iter().map(|(id, _)| id).collect(),
            _ => BTreeSet::new(),
        },
        gates: record.fields.gates,
        check,
        created_by: record.created_by,
        created_at_ms: record.created_at_ms,
    })
}

fn worker(connection: &Connection, id: AgentId) -> Result<Worker> {
    let agent = agent(connection, id)?;
    let active = is_active(connection, id)?;
    Ok(Worker {
        agent: id,
        name: agent.name,
        activity: active.then_some(agent.activity),
        workspace: agent.workspace,
        line: workspace(connection, agent.workspace)?.and_then(|workspace| workspace.line),
    })
}

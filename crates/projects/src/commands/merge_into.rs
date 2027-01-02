use huxflux_agents::agent;
use huxflux_kernel::{Error, Result, TaskId};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_tasks::{TaskState, task};
use huxflux_workspaces::workspace;

use crate::{
    projects_flow::{led_by, settle},
    projects_merging::{add, checked_work, line_in, merge_as_leader},
    projects_model::{ProjectMerge, ProjectMergeState, ProjectRecord, ProjectState},
    projects_store,
};

#[derive(Clone, Debug)]
pub enum Work {
    /// A finished task, exactly as it was checked.
    Task(TaskId),
    /// What the leader itself did, up to this revision.
    Own { revision: String },
}

/// Asks for a merge into the project's line, or into another one. The leader is told how it ended.
pub fn merge_into(
    tx: &mut Tx<'_>,
    caller: Caller,
    work: Work,
    into: Option<&str>,
) -> Result<Attempted<ProjectMerge>> {
    let (project, _) = led_by(tx.connection(), caller)?;
    if matches!(project.state, ProjectState::Draft | ProjectState::Closed) {
        return Err(Error::conflict("project_not_active", "The project isn't active."));
    }
    let work = found(tx, &project, work)?;
    let line = line_in(tx, &project, work.repository)?;
    let Some(into) = into.map(str::trim).filter(|into| *into != line) else {
        let id = add(tx, &project, work)?.id;
        settle(tx, project.id)?;
        let merge = projects_store::merge(tx.connection(), id)?.ok_or_else(gone)?.merge;
        return Ok(Attempted::Done(merge));
    };
    let open = projects_store::open_merges(tx.connection(), project.id)?;
    let is_busy = |merge: &ProjectMerge| {
        merge.state == ProjectMergeState::Merging && merge.repository == work.repository
    };
    if open.iter().any(|record| is_busy(&record.merge)) {
        return Err(Error::conflict("already_merging", "Wait until the last merge has ended."));
    }
    match merge_as_leader(tx, &project, work.workspace, &work.revision, into)? {
        Attempted::Done(merge) => {
            let work = ProjectMerge { line: into.into(), state: ProjectMergeState::Merging, ..work };
            let record = projects_store::add_merge(tx.connection(), project.id, &work)?;
            projects_store::merge_started(tx.connection(), record.id, merge)?;
            Ok(Attempted::Done(work))
        }
        Attempted::NotAllowed(decision) => Ok(Attempted::NotAllowed(decision)),
    }
}

fn gone() -> Error {
    Error::conflict("nothing_to_merge", "There is nothing to merge any more.")
}

fn found(tx: &Tx<'_>, project: &ProjectRecord, work: Work) -> Result<ProjectMerge> {
    match work {
        Work::Task(id) => {
            let task = task(tx.connection(), id)?.task;
            if task.project != Some(project.id) {
                return Err(Error::not_found("task_not_found", "There is no such task."));
            }
            if task.state != TaskState::Done {
                return Err(Error::conflict("task_not_done", "The task isn't done yet."));
            }
            checked_work(tx.connection(), &task)?.ok_or_else(|| {
                Error::conflict("not_checked", "No checked work of this task is in version control.")
            })
        }
        Work::Own { revision } => {
            let own = agent(tx.connection(), project.leader)?.workspace;
            let repository = workspace(tx.connection(), own)?.and_then(|place| place.repository);
            Ok(ProjectMerge {
                task: None,
                workspace: own,
                repository: repository
                    .ok_or_else(|| Error::conflict("no_repository", "You don't work in a repository."))?,
                revision,
                line: String::new(),
                state: ProjectMergeState::Waiting,
                problem: None,
            })
        }
    }
}

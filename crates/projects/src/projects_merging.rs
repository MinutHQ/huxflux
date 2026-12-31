//! Finished work comes together in the project's line, one at a time per repository.

use std::collections::BTreeSet;

use huxflux_agents::{check_room, new_line_name};
use huxflux_kernel::{Error, ProjectId, RepositoryId, Result, TaskId, WorkspaceId};
use huxflux_policy::{Attempted, Caller, Decision, Subject};
use huxflux_store::Tx;
use huxflux_tasks::{CheckState, Task, TaskState, passed_gates, return_task, task};
use huxflux_workspaces::{
    Merge, MergeState, NewMerge, merge_work, project_line, set_project_line, workspace,
};
use rusqlite::Connection;

use crate::{
    projects_model::{ProjectMerge, ProjectMergeState, ProjectRecord, ProjectState},
    projects_store::{self, MergeRecord, Urgency},
};

/// Exactly the work that the gates have passed. Nothing if it wasn't checked or has no version control.
pub(crate) fn checked_work(connection: &Connection, task: &Task) -> Result<Option<ProjectMerge>> {
    let (Some(worker), Some(check)) = (&task.worker, &task.check) else { return Ok(None) };
    let repository = workspace(connection, worker.workspace)?.and_then(|place| place.repository);
    let revision = check.revision.clone().filter(|_| check.state == CheckState::Passed);
    Ok(repository.zip(revision).map(|(repository, revision)| ProjectMerge {
        task: Some(task.id),
        workspace: worker.workspace,
        repository,
        revision,
        line: String::new(),
        state: ProjectMergeState::Waiting,
        problem: None,
    }))
}

/// The project's line in this repository. It gets its name when it is needed first.
pub(crate) fn line_in(tx: &mut Tx<'_>, project: &ProjectRecord, repository: RepositoryId) -> Result<String> {
    if let Some(known) = project_line(tx.connection(), project.id, repository)? {
        return Ok(known.line);
    }
    let id = project.id.to_string();
    let short = id.get(id.len().saturating_sub(4)..).unwrap_or(&id);
    // With a part of the ID, because the name may be in use by a worker or another project.
    let name = format!("{} {short}", project.name.chars().take(30).collect::<String>());
    let line = new_line_name(tx.connection(), &name, short)?;
    set_project_line(tx, project.id, repository, &line)?;
    Ok(line)
}

pub(crate) fn add(tx: &mut Tx<'_>, project: &ProjectRecord, work: ProjectMerge) -> Result<MergeRecord> {
    let line = line_in(tx, project, work.repository)?;
    projects_store::add_merge(tx.connection(), project.id, &ProjectMerge { line, ..work })
}

/// Starts every merge that can start now, and gives conflicts back to workers that have time.
pub(crate) fn go_on_merging(tx: &mut Tx<'_>, project: &ProjectRecord) -> Result<()> {
    if matches!(project.state, ProjectState::Draft | ProjectState::Closed) {
        return Ok(());
    }
    let open = projects_store::open_merges(tx.connection(), project.id)?;
    let in_state = |state| open.iter().filter(move |record| record.merge.state == state);
    let mut taken: BTreeSet<_> =
        in_state(ProjectMergeState::Merging).map(|record| record.merge.repository).collect();
    for record in in_state(ProjectMergeState::Returning) {
        give_back(tx, project.id, record)?;
    }
    for record in in_state(ProjectMergeState::Waiting) {
        if !taken.contains(&record.merge.repository) && start(tx, project, record)? {
            taken.insert(record.merge.repository);
        }
    }
    Ok(())
}

/// Whether the others have to wait for it.
fn start(tx: &mut Tx<'_>, project: &ProjectRecord, record: &MergeRecord) -> Result<bool> {
    let ProjectMerge { task: id, workspace, revision, line, .. } = &record.merge;
    if let Some(id) = id
        && task(tx.connection(), *id)?.task.state != TaskState::Done
    {
        projects_store::forget_merge(tx.connection(), record.id)?;
        return Ok(false);
    }
    let problem = match merge_as_leader(tx, project, *workspace, revision, line) {
        Ok(Attempted::Done(merge)) => {
            projects_store::merge_started(tx.connection(), record.id, merge)?;
            return Ok(true);
        }
        Ok(Attempted::NotAllowed(Decision::WaitingForUser(_))) => return Ok(true),
        Ok(Attempted::NotAllowed(Decision::WaitingForGates(gates))) => {
            format!("It has to pass {} first.", gates.join(", "))
        }
        Ok(Attempted::NotAllowed(Decision::Declined)) => "The user said no to it.".into(),
        Ok(Attempted::NotAllowed(_)) => "The user's settings don't allow it.".into(),
        // Something else is merged from this workspace. The end of that is an event too.
        Err(error) if error.code() == "already_merging" => return Ok(true),
        Err(error) => error.to_string(),
    };
    give_up(tx, record, &problem).map(|()| false)
}

pub(crate) fn merge_as_leader(
    tx: &mut Tx<'_>,
    project: &ProjectRecord,
    workspace: WorkspaceId,
    revision: &str,
    into: &str,
) -> Result<Attempted<huxflux_kernel::MergeId>> {
    let passed = passed_gates(tx.connection(), workspace, revision)?;
    let new = NewMerge { into: into.into(), revision: Some(revision.into()), start: None };
    let leader = Caller::Agent(Subject { agent: project.leader, project: Some(project.id) });
    merge_work(tx, leader, workspace, new, passed)
}

fn give_up(tx: &mut Tx<'_>, record: &MergeRecord, problem: &str) -> Result<()> {
    projects_store::save_merge(tx.connection(), record.id, ProjectMergeState::NotMerged, Some(problem))?;
    let what = named(tx.connection(), &record.merge)?;
    let text = format!("{what} is not merged into {}. {problem}", record.merge.line);
    projects_store::add_news(tx.connection(), record.project, &about(record.merge.task), &text, Urgency::Now)
}

/// Whose merge it was. The caller then settles the project.
pub(crate) fn merge_ended(tx: &mut Tx<'_>, merge: &Merge) -> Result<Option<ProjectId>> {
    let Some(record) = projects_store::merge_started_as(tx.connection(), &merge.id.to_string())? else {
        return Ok(None);
    };
    let project = record.project;
    match merge.state {
        MergeState::Merging => return Ok(None),
        MergeState::Merged => {
            projects_store::save_merge(tx.connection(), record.id, ProjectMergeState::Merged, None)?;
            let what = named(tx.connection(), &record.merge)?;
            let text = format!("{what} is merged into {}.", merge.into);
            let line = project_line(tx.connection(), project, record.merge.repository)?;
            // The leader waits for a merge that it asked for itself.
            let by_hub = record.merge.task.is_some() && line.is_some_and(|line| line.line == merge.into);
            let urgency = if by_hub { Urgency::IfUseful } else { Urgency::Now };
            projects_store::add_news(tx.connection(), project, &about(record.merge.task), &text, urgency)?;
        }
        MergeState::Conflicts => {
            let paths = merge.conflicts.join(", ");
            let problem = format!("It conflicts with {} in: {paths}.", merge.into);
            if record.merge.task.is_some() {
                let state = ProjectMergeState::Returning;
                projects_store::save_merge(tx.connection(), record.id, state, Some(&problem))?;
            } else {
                give_up(tx, &record, &problem)?;
            }
        }
        MergeState::Failed => {
            let failure = merge.failure.as_ref().map(|failure| failure.message.as_str());
            give_up(tx, &record, failure.unwrap_or("It failed."))?;
        }
    }
    Ok(Some(project))
}

/// A conflict is work for the one who knows the changes. It waits if the project is full.
fn give_back(tx: &mut Tx<'_>, project: ProjectId, record: &MergeRecord) -> Result<()> {
    let ProjectMerge { task: Some(id), line, problem, .. } = &record.merge else { return Ok(()) };
    let details = task(tx.connection(), *id)?.task;
    let worker = details.worker.as_ref().map(|worker| worker.agent);
    if details.state != TaskState::Done {
        return projects_store::forget_merge(tx.connection(), record.id);
    }
    if check_room(tx.connection(), Some(project), worker).is_err() {
        return Ok(());
    }
    let problem = problem.as_deref().unwrap_or_default();
    let reason = format!(
        "Your work can't be merged. {problem} Merge {line} into your own line first. It is already in your \
         local repository, so there is nothing to fetch."
    );
    match return_task(tx, *id, &reason) {
        Ok(()) => projects_store::forget_merge(tx.connection(), record.id),
        Err(error) => give_up(tx, record, &format!("{problem} {error}")),
    }
}

/// `#4 "Dark mode"`, or the leader's own work.
fn named(connection: &Connection, merge: &ProjectMerge) -> Result<String> {
    let Some(id) = merge.task else { return Ok(format!("Your work {}", merge.revision)) };
    let task = task(connection, id)?.task;
    Ok(format!("#{} \"{}\" is done and its work", task.number, task.title))
}

/// For every way to start on a task: a new worker begins with the project's line, so what the task builds on
/// has to be there.
pub fn may_start(connection: &Connection, task: &Task) -> Result<()> {
    // Tasks can name a project that doesn't exist.
    let Some(id) = task.project else { return Ok(()) };
    if projects_store::project(connection, id)?.is_some() && waits_for_merge(connection, id, task)? {
        let text = "What it builds on is still being merged. Try again when that is done. A leader is told.";
        return Err(Error::conflict("not_merged_yet", text));
    }
    Ok(())
}

/// Whether the work that this task builds on is still on its way into the project's line.
pub(crate) fn waits_for_merge(connection: &Connection, project: ProjectId, waiting: &Task) -> Result<bool> {
    let open = projects_store::open_merges(connection, project)?;
    for id in &waiting.depends_on {
        if open.iter().any(|record| record.merge.task == Some(*id)) {
            return Ok(true);
        }
        let earlier = task(connection, *id)?.task;
        if earlier.state != TaskState::Done || earlier.project != Some(project) {
            continue;
        }
        // Its merge is only added in the reaction to its end.
        if let Some(work) = checked_work(connection, &earlier)?
            && !projects_store::knows_merge(connection, project, &work)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn about(task: Option<TaskId>) -> String {
    task.map_or_else(|| "own work".into(), |id| format!("task:{id}"))
}

//! The only way a task changes, whoever causes it.

use std::collections::BTreeSet;

use huxflux_agents::{agent, tell_agent, work_finished};
use huxflux_kernel::{ChangeId, Error, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::{Role, role, set_role};
use huxflux_workspaces::workspace;
use rusqlite::Connection;
use serde_json::Map;

use crate::{
    tasks_access::Who,
    tasks_checks::CheckState,
    tasks_events::{TaskEvent, TaskNews},
    tasks_history::difference,
    tasks_model::{Fields, TaskEdit, TaskRecord, task_not_found},
    tasks_state::{Stage, Step, next, state},
    tasks_store::{self, CheckRecord},
};

/// The hub itself, because of a result from a machine.
pub(crate) const HUB: &str = "hub";

pub(crate) fn who(connection: &Connection, caller: Caller) -> Result<Who> {
    let subject = match caller {
        Caller::User => return Ok(Who::User),
        Caller::Outside(id) => return Ok(Who::Outside(id)),
        Caller::Agent(subject) => subject,
    };
    let place = workspace(connection, agent(connection, subject.agent)?.workspace)?;
    Ok(Who::Agent {
        agent: subject.agent,
        leads: role(connection, subject.agent)?.0 == Role::Leader,
        project: subject.project,
        repository: place.and_then(|place| place.repository),
    })
}

pub(crate) fn find(connection: &Connection, id: TaskId) -> Result<TaskRecord> {
    tasks_store::task(connection, id)?.ok_or_else(task_not_found)
}

/// The fields after this step, if the task can take it now.
pub(crate) fn stepped(task: &TaskRecord, step: Step) -> Result<Fields> {
    let now = task.fields.stage;
    let stage = next(now, step).ok_or_else(|| {
        Error::conflict("wrong_state", format!("This can't be done while the task is {}.", now.as_str()))
    })?;
    Ok(Fields { stage, blocked: None, ..task.fields.clone() })
}

/// Saves what is different, remembers who did it and tells everyone.
pub(crate) fn change(tx: &mut Tx<'_>, by: &str, task: &TaskRecord, fields: Fields) -> Result<TaskRecord> {
    let (before, after) = difference(&task.fields, &fields)?;
    let changed = TaskRecord { fields, ..task.clone() };
    if before.is_empty() {
        return Ok(changed);
    }
    let names: Vec<String> = before.keys().cloned().collect();
    tasks_store::save_fields(tx.connection(), &changed)?;
    let at_ms = tx.now().as_millisecond();
    let edit = TaskEdit { id: ChangeId::generate(), by: by.into(), before, after, can_undo: false, at_ms };
    tasks_store::add_change(tx.connection(), task.id, &edit)?;

    let (was, is) = (task.fields.stage, changed.fields.stage);
    if let Some(worker) = task.fields.worker.filter(|_| was.is_active())
        && !(is.is_active() && changed.fields.worker == Some(worker))
        && let (Role::WorkerWithTask, project) = role(tx.connection(), worker)?
    {
        set_role(tx, worker, Role::Worker, project)?;
    }
    if was != Stage::Done
        && is == Stage::Done
        && let Some(worker) = changed.fields.worker
    {
        work_finished(tx, worker)?;
    }
    if was == Stage::Checking && is != Stage::Checking {
        stop_check(tx, task.id)?;
    }
    publish(tx, &changed, TaskEvent::Changed, Some(by), &names)?;
    if (was == Stage::Done) != (is == Stage::Done) || is == Stage::Closed {
        for dependent in tasks_store::dependents(tx.connection(), task.id)? {
            publish(tx, &dependent, TaskEvent::Changed, None, &[])?;
        }
    }
    Ok(changed)
}

pub(crate) fn created(tx: &mut Tx<'_>, task: &TaskRecord) -> Result<()> {
    let edit = TaskEdit {
        id: ChangeId::generate(),
        by: task.created_by.clone(),
        before: Map::new(),
        after: Map::new(),
        can_undo: false,
        at_ms: task.created_at_ms,
    };
    tasks_store::add_change(tx.connection(), task.id, &edit)?;
    publish(tx, task, TaskEvent::Created, Some(&task.created_by), &[])
}

/// A result that is still on its way must not move the task any more.
fn stop_check(tx: &mut Tx<'_>, task: TaskId) -> Result<()> {
    if let Some(mut last) = tasks_store::last_check(tx.connection(), task)?
        && last.check.state.is_open()
    {
        last.check.state = CheckState::Stopped;
        save_check(tx, &last)?;
    }
    Ok(())
}

pub(crate) fn save_check(tx: &mut Tx<'_>, record: &CheckRecord) -> Result<()> {
    tasks_store::save_check(tx.connection(), record)?;
    tx.publish(NewEvent::new(
        format!("task:{}", record.task),
        None,
        &TaskEvent::CheckChanged(record.check.clone()),
    )?)
}

/// Without the text, which can be long. `changed` says whether it is worth loading again.
pub(crate) fn publish(
    tx: &mut Tx<'_>,
    task: &TaskRecord,
    happened: fn(TaskNews) -> TaskEvent,
    by: Option<&str>,
    changed: &[String],
) -> Result<()> {
    let waits = !tasks_store::waits_for(tx.connection(), task.id)?.is_empty();
    let news = TaskNews {
        id: task.id,
        number: task.number,
        title: task.fields.title.clone(),
        project: task.project,
        state: state(task.fields.stage, waits),
        worker: task.fields.worker,
        changed: changed.to_vec(),
    };
    tx.publish(NewEvent::new(
        format!("task:{}", task.id),
        by.filter(|by| *by != HUB).map(Into::into),
        &happened(news),
    )?)
}

/// A worker that is gone isn't told anything. The board shows that it is gone.
pub(crate) fn tell(tx: &mut Tx<'_>, task: &TaskRecord, caller: Option<Caller>, text: String) -> Result<()> {
    let Some(worker) = task.fields.worker else { return Ok(()) };
    let itself = matches!(caller, Some(Caller::Agent(subject)) if subject.agent == worker);
    if !itself {
        tell_agent(tx, worker, format!("task:{}", task.id), text)?;
    }
    Ok(())
}

/// Every one must exist and be visible, and none may wait for this task.
pub(crate) fn check_dependencies(
    connection: &Connection,
    who: Who,
    task: TaskId,
    depends_on: &BTreeSet<TaskId>,
) -> Result<()> {
    for id in depends_on {
        let needed = find(connection, *id)?;
        if !who.sees(&needed) {
            return Err(task_not_found());
        }
    }
    if tasks_store::is_needed_by(connection, task, depends_on)? {
        return Err(Error::conflict("waits_for_itself", "These tasks would wait for each other forever."));
    }
    Ok(())
}

use huxflux_artifacts::made_since;
use huxflux_kernel::{MachineId, Result};
use huxflux_machines::Listener;
use huxflux_protocol::{COMMAND_FAILED, Failure, GatesDone, RunnerEvent};
use huxflux_store::Tx;
use rusqlite::Connection;

use crate::{
    tasks_checks::{CheckState, Evidence, Verdict, has_failed_too_often, judge, shown},
    tasks_flow::{HUB, change, find, save_check, stepped, tell},
    tasks_model::{Blocked, Fields, TaskRecord, Unblocker},
    tasks_state::Step,
    tasks_store::{self, CheckRecord},
};

/// Handles the results of gates, and leaves everything else to `L`.
pub struct TasksListener<L>(pub L);

impl<L: Listener> Listener for TasksListener<L> {
    fn received(&self, tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()> {
        if let Some(command) = event.command
            && let Some(check) = tasks_store::check_started_by(tx.connection(), machine, command)?
        {
            return gates_ended(tx, check, event);
        }
        self.0.received(tx, machine, event)
    }
}

fn gates_ended(tx: &mut Tx<'_>, mut record: CheckRecord, event: &RunnerEvent) -> Result<()> {
    if record.check.state != CheckState::Running {
        return Ok(());
    }
    let task = find(tx.connection(), record.task)?;
    if event.kind == COMMAND_FAILED {
        // The work may be fine, so this isn't for the worker to solve.
        let failure: Failure = event.content()?;
        record.check.state = CheckState::Failed;
        record.check.problem = Some(failure.message.clone());
        save_check(tx, &record)?;
        return block(tx, &task, format!("The checks could not run. {}", failure.message));
    }
    let done: GatesDone = event.content()?;
    let made = evidence(tx.connection(), &task)?;
    let shown = shown(&record.gates, &made);
    let verdict = judge(&record.gates, &done, &shown);
    // Results from while the files changed say nothing about this revision.
    record.check.revision = done.revision.filter(|_| done.unfit.is_none());
    record.check.results = done.results;
    record.check.results.extend(shown);
    record.check.artifacts = made;
    match verdict {
        Verdict::Review => {
            record.check.state = CheckState::Review;
            save_check(tx, &record)
        }
        Verdict::Passed => {
            record.check.state = CheckState::Passed;
            save_check(tx, &record)?;
            change(tx, HUB, &task, stepped(&task, Step::Pass)?).map(drop)
        }
        Verdict::Failed(why) => {
            record.check.state = CheckState::Failed;
            record.check.problem = Some(why.clone());
            save_check(tx, &record)?;
            if has_failed_too_often(&tasks_store::check_states(tx.connection(), task.id)?) {
                return block(tx, &task, format!("The checks keep failing. {why}"));
            }
            let task = change(tx, HUB, &task, stepped(&task, Step::Fail)?)?;
            tell(tx, &task, None, format!("{why}\n\nSolve this and report the task finished again."))
        }
    }
}

/// A worker may also have shown something for an earlier task, or that the user rejected.
fn evidence(connection: &Connection, task: &TaskRecord) -> Result<Vec<Evidence>> {
    let Some(worker) = task.fields.worker else { return Ok(Vec::new()) };
    let Some(since) = tasks_store::shown_since_ms(connection, task.id, worker)? else {
        return Ok(Vec::new());
    };
    let made = made_since(connection, worker, since)?.into_iter();
    let evidence = made.map(|made| Evidence {
        artifact: made.artifact.id,
        number: made.artifact.number,
        version: made.version,
        title: made.artifact.title,
        artifact_kind: made.artifact.kind,
    });
    Ok(evidence.collect())
}

fn block(tx: &mut Tx<'_>, task: &TaskRecord, reason: String) -> Result<()> {
    let waits_for = if task.project.is_some() { Unblocker::Leader } else { Unblocker::User };
    let blocked = Some(Blocked { reason, waits_for, by: HUB.into() });
    change(tx, HUB, task, Fields { blocked, ..stepped(task, Step::Block)? }).map(drop)
}

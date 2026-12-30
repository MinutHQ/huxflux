use huxflux_agents::is_active;
use huxflux_kernel::{Error, Result, TaskId};
use huxflux_store::Tx;
use huxflux_tools::{Role, role, set_role};

use crate::{
    tasks_flow::{HUB, change, find, stepped, tell},
    tasks_state::Step,
    tasks_store,
};

/// Done work can't be used as it is, so its worker goes on with it. For the feature that merges it.
pub fn return_task(tx: &mut Tx<'_>, id: TaskId, reason: &str) -> Result<()> {
    let task = find(tx.connection(), id)?;
    let fields = stepped(&task, Step::Return)?;
    let Some(worker) = task.fields.worker else {
        return Err(Error::conflict("no_worker", "Nobody worked on this task."));
    };
    if !is_active(tx.connection(), worker)? || tasks_store::task_of(tx.connection(), worker)?.is_some() {
        return Err(Error::conflict("worker_busy", "The worker is gone or works on another task."));
    }
    let (role, project) = role(tx.connection(), worker)?;
    if role != Role::Leader {
        set_role(tx, worker, Role::WorkerWithTask, project)?;
    }
    let task = change(tx, HUB, &task, fields)?;
    tell(tx, &task, None, format!("{reason}\n\nSolve this and report the task finished again."))
}

use huxflux_kernel::{Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_access::Who,
    tasks_flow::{change, find, stepped, who},
    tasks_model::{Blocked, Fields, Unblocker, check_remark},
    tasks_state::Step,
};

/// Says why the task can't go on. In a project, the leader solves it, unless the leader or the user is stuck.
pub fn block_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId, reason: &str) -> Result<()> {
    let task = find(tx.connection(), id)?;
    let who = who(tx.connection(), caller)?;
    who.must_take_part(&task)?;
    let waits_for = match who {
        Who::Agent { leads, .. } if task.project.is_some() && !(leads && who.works_on(&task)) => {
            Unblocker::Leader
        }
        _ => Unblocker::User,
    };
    let blocked = Some(Blocked { reason: check_remark(reason)?, waits_for, by: caller.name() });
    let fields = Fields { blocked, ..stepped(&task, Step::Block)? };
    change(tx, &caller.name(), &task, fields).map(drop)
}

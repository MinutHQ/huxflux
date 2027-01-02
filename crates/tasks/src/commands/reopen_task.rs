use huxflux_kernel::{Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_flow::{change, find, stepped, who},
    tasks_model::Fields,
    tasks_state::Step,
};

/// Puts a finished or closed task back on the board, without a worker.
pub fn reopen_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId) -> Result<()> {
    let task = find(tx.connection(), id)?;
    who(tx.connection(), caller)?.must_manage(&task)?;
    let fields = Fields { worker: None, ..stepped(&task, Step::Reopen)? };
    change(tx, &caller.name(), &task, fields).map(drop)
}

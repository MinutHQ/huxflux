use huxflux_kernel::{Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_flow::{change, find, stepped, who},
    tasks_state::Step,
};

/// It won't be done. Its worker isn't stopped.
pub fn close_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId) -> Result<()> {
    let task = find(tx.connection(), id)?;
    who(tx.connection(), caller)?.must_manage(&task)?;
    change(tx, &caller.name(), &task, stepped(&task, Step::Close)?).map(drop)
}

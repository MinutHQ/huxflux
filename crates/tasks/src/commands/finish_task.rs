use huxflux_kernel::{Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_flow::{change, find, stepped},
    tasks_state::Step,
};

/// The user decides that it is done, whatever the gates say.
pub fn finish_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId) -> Result<()> {
    caller.require_user()?;
    let task = find(tx.connection(), id)?;
    change(tx, &caller.name(), &task, stepped(&task, Step::Finish)?).map(drop)
}

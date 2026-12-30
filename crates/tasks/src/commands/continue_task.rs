use huxflux_kernel::{Error, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_access::Who,
    tasks_flow::{change, find, stepped, tell, who},
    tasks_model::{Unblocker, check_remark},
    tasks_state::Step,
};

/// Ends a block. The worker is told, with `text`. A worker can end only a block of its own.
pub fn continue_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId, text: Option<&str>) -> Result<()> {
    let task = find(tx.connection(), id)?;
    let who = who(tx.connection(), caller)?;
    who.must_take_part(&task)?;
    let fields = stepped(&task, Step::Continue)?;
    let may = task.fields.blocked.as_ref().is_some_and(|blocked| {
        let leader_can = who.manages(&task) && blocked.waits_for == Unblocker::Leader;
        who == Who::User || leader_can || blocked.by == caller.name()
    });
    if !may {
        return Err(Error::denied("not_yours_to_solve", "Someone else has to let this task go on."));
    }
    let text = text.map(check_remark).transpose()?;
    let task = change(tx, &caller.name(), &task, fields)?;
    let text = text.map_or_else(String::new, |text| format!("\n\n{text}"));
    tell(tx, &task, Some(caller), format!("You can go on with your task now.{text}"))
}

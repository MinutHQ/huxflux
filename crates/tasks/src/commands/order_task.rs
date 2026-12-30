use huxflux_kernel::{Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    tasks_flow::{find, who},
    tasks_store,
};

/// Moves a task on the board: right before another one, or to the end.
pub fn order_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId, before: Option<TaskId>) -> Result<()> {
    let who = who(tx.connection(), caller)?;
    who.must_manage(&find(tx.connection(), id)?)?;
    if let Some(before) = before {
        who.must_manage(&find(tx.connection(), before)?)?;
    }
    if before == Some(id) {
        return Ok(());
    }
    tasks_store::move_before(tx.connection(), id, before)?;
    tx.publish(NewEvent {
        topic: format!("task:{id}"),
        kind: "task.moved",
        actor: Some(caller.name()),
        data: serde_json::json!({ "id": id, "before": before }),
    })
}

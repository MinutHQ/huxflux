use huxflux_kernel::{ChangeId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    commands::change_task::save, tasks_access::Who, tasks_flow::find, tasks_history::undone, tasks_store,
};

/// Puts back the title, text, link, repository, dependencies or gates that one change replaced. This is a change too.
pub fn undo_change(tx: &mut Tx<'_>, caller: Caller, id: ChangeId) -> Result<()> {
    caller.require_user()?;
    let (task, edit) = tasks_store::change(tx.connection(), id)?
        .ok_or_else(|| Error::not_found("change_not_found", "There is no such change."))?;
    if !edit.can_undo {
        return Err(Error::conflict("can_not_undo", "This change can't be undone. Move the task instead."));
    }
    let task = find(tx.connection(), task)?;
    let fields = undone(&task.fields, edit.before, &edit.after)?;
    save(tx, caller, Who::User, &task, fields)
}

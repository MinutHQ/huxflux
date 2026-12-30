use huxflux_kernel::{Error, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_flow::{find, publish},
    tasks_issue::TaskIssue,
    tasks_model::TaskRecord,
    tasks_store,
};

/// The user's answer when an issue is over and a worker is still on it. The other answer is to close the task.
pub fn go_on_with_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId) -> Result<()> {
    caller.require_user()?;
    let task = find(tx.connection(), id)?;
    let issue = task.issue.clone().filter(TaskIssue::is_over);
    let issue =
        issue.ok_or_else(|| Error::conflict("issue_not_over", "The issue of this task isn't over."))?;
    let task = TaskRecord { issue: Some(TaskIssue { goes_on: true, ..issue }), ..task };
    tasks_store::save_issue(tx.connection(), &task)?;
    publish(tx, &task, "task.changed", Some(&caller.name()), &["issue".into()])
}

use huxflux_kernel::{Error, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tasks::{IssueNews, TaskIssue, follow_issue, task_now};

use crate::trackers_store;

/// Nothing goes either way any more. The task keeps its text, and the issue its state.
pub fn unlink_issue(tx: &mut Tx<'_>, caller: Caller, task: TaskId) -> Result<()> {
    caller.require_user()?;
    if trackers_store::link(tx.connection(), task)?.is_none() {
        return Err(Error::not_found("no_issue", "This task isn't linked to an issue."));
    }
    unlink(tx, task)
}

pub(crate) fn unlink(tx: &mut Tx<'_>, task: TaskId) -> Result<()> {
    trackers_store::remove_link(tx.connection(), task)?;
    let issue = task_now(tx.connection(), task)?.issue;
    let issue = TaskIssue { is_linked: false, problem: None, ..issue };
    follow_issue(tx, task, IssueNews { issue, ..IssueNews::default() })
}

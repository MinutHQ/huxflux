use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{commands::review_task::review_task, tasks_checks::CheckState, tasks_model::Review, tasks_store};

/// The user merged all of a worker's work. If exactly that waits for the user's review, it has it now. Anything else,
/// such as work that came later or gates that still run, stays as it is.
pub fn accept_merged(tx: &mut Tx<'_>, worker: AgentId, commits: &[String]) -> Result<()> {
    let Some(task) = tasks_store::task_of(tx.connection(), worker)? else { return Ok(()) };
    let Some(record) = tasks_store::last_check(tx.connection(), task.id)? else { return Ok(()) };
    let is_merged = record.check.revision.is_some_and(|revision| commits.contains(&revision));
    if record.check.state != CheckState::Review || !is_merged {
        return Ok(());
    }
    let answer = Review { approve: true, comment: Some("Merged.".into()), ..Review::default() };
    review_task(tx, Caller::User, task.id, &answer)
}

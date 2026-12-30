use huxflux_kernel::{Error, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_checks::{CheckState, review},
    tasks_flow::{change, find, save_check, stepped, tell},
    tasks_model::{Gate, Review, check_remark},
    tasks_state::Step,
    tasks_store,
};

/// The user's answer about the work that was checked. If it isn't approved, the worker gets the comment and goes on.
pub fn review_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId, answer: &Review) -> Result<()> {
    caller.require_user()?;
    let task = find(tx.connection(), id)?;
    let waiting = tasks_store::last_check(tx.connection(), id)?
        .filter(|record| record.check.state == CheckState::Review)
        .ok_or_else(|| Error::conflict("nothing_to_review", "The task doesn't wait for a review."))?;
    let comment = answer.comment.as_deref().map(check_remark).transpose()?;
    let mut record = waiting;
    record.check.results.push(review(answer.approve, comment.as_deref()));
    if answer.approve {
        record.check.state = CheckState::Passed;
        save_check(tx, &record)?;
        return change(tx, &caller.name(), &task, stepped(&task, Step::Pass)?).map(drop);
    }
    let comment =
        comment.ok_or_else(|| Error::invalid("comment_missing", "Say what has to be different."))?;
    record.check.state = CheckState::Failed;
    save_check(tx, &record)?;
    let task = change(tx, &caller.name(), &task, stepped(&task, Step::Fail)?)?;
    let mut text = format!("The user looked at your work and wants changes:\n\n{comment}");
    if !answer.artifacts_are_fine {
        tasks_store::reject_artifacts(tx.connection(), id, record.check.round, tx.now().as_millisecond())?;
        if record.gates.iter().any(|gate| matches!(gate, Gate::Artifact(_))) {
            text.push_str(
                "\n\nPublish an artifact again when it is done. Earlier ones don't count any more.",
            );
        }
    }
    tell(tx, &task, Some(caller), text)
}

use huxflux_kernel::{CommentId, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    tasks_flow::{find, who},
    tasks_model::{Comment, check_remark},
    tasks_store,
};

/// A note for whoever looks at the task. It wakes nobody. Send the worker a message for that.
pub fn comment_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId, text: &str) -> Result<CommentId> {
    who(tx.connection(), caller)?.must_take_part(&find(tx.connection(), id)?)?;
    comment_as(tx, id, caller.name(), text)
}

/// For the hub itself, which knows who wrote it.
pub fn comment_as(tx: &mut Tx<'_>, id: TaskId, author: String, text: &str) -> Result<CommentId> {
    let comment = Comment {
        id: CommentId::generate(),
        author,
        text: check_remark(text)?,
        created_at_ms: tx.now().as_millisecond(),
    };
    tasks_store::add_comment(tx.connection(), id, &comment)?;
    tx.publish(NewEvent {
        topic: format!("task:{id}"),
        kind: "task.comment_added",
        actor: Some(comment.author.clone()),
        data: serde_json::to_value(&comment)?,
    })?;
    Ok(comment.id)
}

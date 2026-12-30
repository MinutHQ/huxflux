use huxflux_kernel::{ArtifactId, CommentId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    artifacts_model::{Comment, MAX_COMMENTS, NewComment, version_not_found},
    artifacts_queries::find,
    artifacts_store,
};

/// The agent doesn't get it before `send_comments`.
pub fn comment_artifact(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ArtifactId,
    new: NewComment,
) -> Result<CommentId> {
    caller.require_user()?;
    let artifact = find(tx.connection(), caller, id)?;
    let NewComment { version, place, text } = new.checked()?;
    if !(1..=artifact.version).contains(&version) {
        return Err(version_not_found());
    }
    let unsent = |comment: &Comment| comment.sent_at_ms.is_none();
    if artifacts_store::comments(tx.connection(), id)?.into_iter().filter(unsent).count() >= MAX_COMMENTS {
        let text = format!("Send the {MAX_COMMENTS} comments to the agent before you write more.");
        return Err(Error::conflict("too_many_comments", text));
    }
    let comment = Comment {
        id: CommentId::generate(),
        version,
        place,
        text,
        created_at_ms: tx.now().as_millisecond(),
        sent_at_ms: None,
    };
    artifacts_store::add_comment(tx.connection(), id, &comment)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.commented",
        actor: Some(caller.name()),
        data: serde_json::to_value(&comment)?,
    })?;
    Ok(comment.id)
}

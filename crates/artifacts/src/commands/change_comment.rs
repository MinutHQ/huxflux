use huxflux_commonartifacts::{CommentChange, CommentInfo, Right};
use huxflux_kernel::{ArtifactId, CommentId, Error, Result};
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    artifacts_model::{Comment, check_comment},
    artifacts_protocol::comment_info,
    artifacts_store,
    artifacts_visitor::{Allowed, Visitor, not_allowed},
};

fn found(tx: &Tx<'_>, id: ArtifactId, comment: &str) -> Result<Comment> {
    let missing = || Error::not_found("comment_not_found", "There is no such comment.");
    let comment: CommentId = comment.parse().map_err(|_| missing())?;
    let all = artifacts_store::comments(tx.connection(), id)?;
    all.into_iter().find(|one| one.id == comment).ok_or_else(missing)
}

/// An agent didn't write what its user did. A key that isn't for comments doesn't help to change one's own.
fn wrote(visitor: &Visitor, allowed: &Allowed, comment: &Comment) -> bool {
    let is_own = !visitor.is_agent() || comment.by.as_ref().is_some_and(|by| by.agent.is_some());
    is_own && allowed.key_lets(Right::Comment)
}

fn wrote_or_manages(visitor: &Visitor, allowed: &Allowed, comment: &Comment) -> Result<()> {
    if wrote(visitor, allowed, comment) || allowed.rights.has(Right::Write) {
        Ok(())
    } else {
        Err(not_allowed())
    }
}

pub fn change_comment(
    tx: &mut Tx<'_>,
    visitor: &Visitor,
    id: ArtifactId,
    comment: &str,
    change: CommentChange,
) -> Result<CommentInfo> {
    let (_, allowed) = visitor.find(tx.connection(), id)?;
    let mut comment = found(tx, id, comment)?;
    if let Some(text) = change.text {
        if !wrote(visitor, &allowed, &comment) {
            return Err(not_allowed());
        }
        comment.text = check_comment(&text)?;
        comment.edited_at_ms = Some(tx.now().as_millisecond());
    }
    if let Some(resolved) = change.resolved {
        wrote_or_manages(visitor, &allowed, &comment)?;
        comment.resolved = resolved;
    }
    artifacts_store::change_comment(tx.connection(), &comment)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.comment_changed",
        actor: None,
        data: serde_json::to_value(&comment)?,
    })?;
    comment_info(tx.connection(), id, comment)
}

/// Unlike the user in an app of this hub, others can also take back what an agent has got.
pub fn delete_comment(tx: &mut Tx<'_>, visitor: &Visitor, id: ArtifactId, comment: &str) -> Result<()> {
    let (_, allowed) = visitor.find(tx.connection(), id)?;
    let comment = found(tx, id, comment)?;
    wrote_or_manages(visitor, &allowed, &comment)?;
    artifacts_store::remove_comment(tx.connection(), comment.id)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.comment_removed",
        actor: None,
        data: json!({ "id": comment.id }),
    })
}

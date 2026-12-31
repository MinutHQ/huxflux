use huxflux_commonartifacts::{CommentInfo, Right, sha256};
use huxflux_kernel::{ArtifactId, CommentId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    artifacts_model::{Comment, MAX_COMMENTS, NewComment, Origin, Place, version_not_found},
    artifacts_protocol::comment_info,
    artifacts_queries::find,
    artifacts_store::{self, Key, key_reused},
    artifacts_visitor::Visitor,
};

/// Of all that is on one artifact.
const MOST: usize = 1000;

/// The agent doesn't get it before `send_comments`.
pub fn comment_artifact(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ArtifactId,
    new: NewComment,
) -> Result<CommentId> {
    caller.require_user()?;
    let artifact = find(tx.connection(), caller, id)?;
    if artifact.origin == Origin::Elsewhere {
        let text = "Comments on this artifact belong to the server that it is from.";
        return Err(Error::conflict("not_the_home", text));
    }
    let NewComment { version, place, text } = new.checked()?;
    if !(1..=artifact.version).contains(&version) {
        return Err(version_not_found());
    }
    let unsent = |comment: &Comment| comment.sent_at_ms.is_none();
    if artifacts_store::comments(tx.connection(), id)?.into_iter().filter(unsent).count() >= MAX_COMMENTS {
        let text = format!("Send the {MAX_COMMENTS} comments to the agent before you write more.");
        return Err(Error::conflict("too_many_comments", text));
    }
    let comment = Comment { version, place, text, ..empty(tx) };
    save(tx, id, &comment, None)?;
    Ok(comment.id)
}

fn empty(tx: &Tx<'_>) -> Comment {
    Comment {
        id: CommentId::generate(),
        version: 0,
        place: None,
        text: String::new(),
        by: None,
        resolved: false,
        created_at_ms: tx.now().as_millisecond(),
        edited_at_ms: None,
        sent_at_ms: None,
    }
}

fn save(tx: &mut Tx<'_>, id: ArtifactId, comment: &Comment, key: Option<&Key>) -> Result<()> {
    artifacts_store::add_comment(tx.connection(), id, comment, key)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.commented",
        actor: comment.by.is_none().then(|| Caller::User.name()),
        data: serde_json::to_value(comment)?,
    })
}

fn from_elsewhere(place: huxflux_commonartifacts::Place) -> Place {
    match place {
        huxflux_commonartifacts::Place::Quote { text } => Place::Quote { text },
        huxflux_commonartifacts::Place::Area { x, y, width, height } => Place::Area { x, y, width, height },
    }
}

/// A comment that comes from another system, and whether it is new. The same `key` again returns the same one.
pub fn comment_from_elsewhere(
    tx: &mut Tx<'_>,
    visitor: &Visitor,
    id: ArtifactId,
    new: huxflux_commonartifacts::NewComment,
    key: &str,
) -> Result<(CommentInfo, bool)> {
    let (_, allowed) = visitor.find(tx.connection(), id)?;
    allowed.needs(Right::Comment)?;
    let key = Key { key: key.into(), is_for: sha256(&serde_json::to_vec(&new)?) };
    if let Some((known, was_for)) = artifacts_store::comment_with_key(tx.connection(), id, &key.key)? {
        if was_for != key.is_for {
            return Err(key_reused());
        }
        return Ok((comment_info(tx.connection(), id, known)?, false));
    }
    let number =
        artifacts_store::number_of(tx.connection(), id, &new.version)?.ok_or_else(version_not_found)?;
    let NewComment { place, text, .. } =
        NewComment { version: number, place: new.place.map(from_elsewhere), text: new.text }.checked()?;
    if artifacts_store::comments(tx.connection(), id)?.len() >= MOST {
        return Err(Error::conflict("too_many_comments", format!("It has {MOST} comments already.")));
    }
    let by = Some(visitor.by(tx.connection(), id)?);
    let comment = Comment { version: number, place, text, by, ..empty(tx) };
    save(tx, id, &comment, Some(&key))?;
    Ok((comment_info(tx.connection(), id, comment)?, true))
}

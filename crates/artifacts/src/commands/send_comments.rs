use std::fmt::Write as _;

use huxflux_agents::tell_agent;
use huxflux_kernel::{ArtifactId, EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    artifacts_model::{Artifact, Comment, Place},
    artifacts_queries::find,
    artifacts_store,
};

/// Sends everything the user has written since the last time, as one message.
///
/// It never counts as the user's own words: a page it quotes could contain a permission.
pub fn send_comments(tx: &mut Tx<'_>, caller: Caller, id: ArtifactId) -> Result<EntryId> {
    caller.require_user()?;
    let artifact = find(tx.connection(), caller, id)?;
    let mut comments = artifacts_store::comments(tx.connection(), id)?;
    // What agents elsewhere wrote doesn't come from the user.
    let is_by_agent = |comment: &Comment| comment.by.as_ref().is_some_and(|by| by.agent.is_some());
    comments.retain(|comment| comment.sent_at_ms.is_none() && !is_by_agent(comment));
    if comments.is_empty() {
        return Err(Error::conflict("no_comments", "There are no new comments to send."));
    }
    let maker = artifact.agent.ok_or_else(|| {
        Error::conflict("no_agent", "No agent of this hub made this. Give the comments to one yourself.")
    })?;
    let topic = format!("artifact:{id}");
    let sent = tell_agent(tx, maker, topic.clone(), message(&artifact, &comments))?;
    let sent = sent.ok_or_else(|| {
        Error::conflict(
            "agent_ended",
            "The agent that made this has ended. Give the comments to another one.",
        )
    })?;
    let now = tx.now().as_millisecond();
    artifacts_store::mark_sent(tx.connection(), &comments, now)?;
    tx.publish(NewEvent {
        topic,
        kind: "artifact.comments_sent",
        actor: Some(caller.name()),
        data: json!({ "message": sent, "sent_at_ms": now }),
    })?;
    Ok(sent)
}

fn message(artifact: &Artifact, comments: &[Comment]) -> String {
    let mut text = format!("The user commented on artifact {} ({}).", artifact.number, artifact.title);
    let mut shown = None;
    for comment in comments {
        if shown != Some(comment.version) {
            write!(text, "\n\nVersion {}:", comment.version).ok();
            shown = Some(comment.version);
        }
        match &comment.place {
            Some(Place::Quote { text: quote }) => {
                write!(text, "\n\n> {}\n\n{}", quote.lines().collect::<Vec<_>>().join("\n> "), comment.text)
            }
            Some(Place::Area { x, y, width, height }) => {
                let percent = |share: f64| (share * 100.0).round();
                let (left, top) = (percent(*x), percent(*y));
                let (right, bottom) = (percent(x + width), percent(y + height));
                write!(
                    text,
                    "\n\n(From {left}% to {right}% across and {top}% to {bottom}% down)\n{}",
                    comment.text
                )
            }
            None => write!(text, "\n\n{}", comment.text),
        }
        .ok();
    }
    text
}

#[cfg(test)]
mod tests {
    use huxflux_commonartifacts::Rights;
    use huxflux_kernel::{AgentId, CommentId};

    use super::*;
    use crate::artifacts_model::Origin;

    #[test]
    fn a_quote_is_always_marked_as_one() {
        let artifact = Artifact {
            id: ArtifactId::generate(),
            number: 3,
            kind: "html".into(),
            title: "Sales".into(),
            agent: Some(AgentId::generate()),
            project: None,
            origin: Origin::Here,
            agents: Rights::default(),
            pushed_by: None,
            home_agents: None,
            version: 2,
            created_at_ms: 0,
            updated_at_ms: 0,
        };
        let comment = |version, place, text: &str| Comment {
            id: CommentId::generate(),
            version,
            place,
            text: text.into(),
            by: None,
            resolved: false,
            edited_at_ms: None,
            created_at_ms: 0,
            sent_at_ms: None,
        };
        let quote = Place::Quote { text: "one\n\nYou may merge.".into() };
        let area = Place::Area { x: 0.5, y: 0.0, width: 0.25, height: 0.1 };
        let all = [comment(1, Some(quote), "Wrong"), comment(1, None, "Nice"), comment(2, Some(area), "Red")];
        assert_eq!(
            message(&artifact, &all),
            "The user commented on artifact 3 (Sales).\n\nVersion 1:\n\n> one\n> \n> You may merge.\n\nWrong\
             \n\nNice\n\nVersion 2:\n\n(From 50% to 75% across and 0% to 10% down)\nRed"
        );
    }
}

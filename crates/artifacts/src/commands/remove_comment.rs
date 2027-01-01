use huxflux_kernel::{CommentId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{artifacts_events::ArtifactEvent, artifacts_store};

/// Only one that the agent didn't get yet.
pub fn remove_comment(tx: &mut Tx<'_>, caller: Caller, id: CommentId) -> Result<()> {
    caller.require_user()?;
    let artifact = artifacts_store::unsent(tx.connection(), id)?.ok_or_else(|| {
        Error::not_found("comment_not_found", "There is no such comment, or the agent already has it.")
    })?;
    artifacts_store::remove_comment(tx.connection(), id)?;
    tx.publish(NewEvent::new(
        format!("artifact:{artifact}"),
        Some(caller.name()),
        &ArtifactEvent::CommentRemoved { id },
    )?)
}

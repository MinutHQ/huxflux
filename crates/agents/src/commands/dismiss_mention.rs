use huxflux_kernel::{EntryId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{agents_events::AgentEvent, agents_tags_store::close_mention};

/// The user has seen where they were tagged, and doesn't want to answer.
pub fn dismiss_mention(tx: &mut Tx<'_>, caller: Caller, entry: EntryId) -> Result<()> {
    caller.require_user()?;
    let Some(agent) = close_mention(tx.connection(), entry)? else { return Ok(()) };
    let seen = AgentEvent::MentionDismissed { entry };
    tx.publish(NewEvent::new(format!("agent:{agent}"), Some(caller.name()), &seen)?)
}

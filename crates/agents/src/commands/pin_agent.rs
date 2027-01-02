use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_archive_flow::publish, agents_archive_store, agents_events::AgentEvent,
    agents_model::agent_not_found, agents_store,
};

/// Keeps a chat at the top of lists, on all devices. Pinning it again doesn't change its place.
pub fn pin_agent(tx: &mut Tx<'_>, caller: Caller, id: AgentId, is_pinned: bool) -> Result<()> {
    caller.require_user()?;
    agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    if agents_archive_store::is_pinned(tx.connection(), id)? == is_pinned {
        return Ok(());
    }
    let pinned_at_ms = is_pinned.then(|| tx.now().as_millisecond());
    agents_archive_store::save_pinned(tx.connection(), id, pinned_at_ms)?;
    publish(tx, id, Some(caller), &AgentEvent::PinnedChanged { pinned_at_ms })
}

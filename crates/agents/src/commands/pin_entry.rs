use huxflux_kernel::{AgentId, EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_entry_store::visible_entry, agents_events::AgentEvent, agents_model::agent_not_found,
    agents_pins::MOST_PINS, agents_pins_store, agents_replies::entry_not_found, agents_store,
};

/// Puts an entry in the list beside its chat, on all devices, or takes it out. The agent doesn't learn of it.
pub fn pin_entry(
    tx: &mut Tx<'_>,
    caller: Caller,
    agent: AgentId,
    entry: EntryId,
    is_pinned: bool,
) -> Result<()> {
    caller.require_user()?;
    agents_store::agent(tx.connection(), agent)?.ok_or_else(agent_not_found)?;
    visible_entry(tx.connection(), agent, entry)?.ok_or_else(entry_not_found)?;
    if agents_pins_store::is_pinned(tx.connection(), entry)? == is_pinned {
        return Ok(());
    }
    let pinned_at_ms = is_pinned.then(|| tx.now().as_millisecond());
    if let Some(at_ms) = pinned_at_ms {
        if agents_pins_store::count(tx.connection(), agent)? >= MOST_PINS {
            let text = format!("A chat can have {MOST_PINS} pinned messages. Unpin one first.");
            return Err(Error::conflict("too_many_pins", text));
        }
        agents_pins_store::add(tx.connection(), agent, entry, at_ms)?;
    } else {
        agents_pins_store::remove(tx.connection(), entry)?;
    }
    let changed = AgentEvent::EntryPinned { id: entry, pinned_at_ms };
    tx.publish(NewEvent::new(format!("agent:{agent}"), Some(caller.name()), &changed)?)
}

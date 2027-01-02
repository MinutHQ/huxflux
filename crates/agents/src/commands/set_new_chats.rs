use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_defaults::{NewChats, checked},
    agents_defaults_store::save_defaults,
    agents_events::AgentEvent,
};

/// Counts for chats that start from now on.
pub fn set_new_chats(tx: &mut Tx<'_>, caller: Caller, defaults: NewChats) -> Result<()> {
    caller.require_user()?;
    let defaults = checked(defaults)?;
    save_defaults(tx.connection(), &defaults)?;
    let event = AgentEvent::NewChatsChanged(defaults);
    tx.publish(NewEvent::new("new_chats", Some(caller.name()), &event)?)
}

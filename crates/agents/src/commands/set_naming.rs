use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_events::AgentEvent,
    agents_naming::{Naming, check_naming},
    agents_naming_store::save_naming,
};

/// Applies from the next name. Agents keep the names that they have.
pub fn set_naming(tx: &mut Tx<'_>, caller: Caller, naming: Naming) -> Result<()> {
    caller.require_user()?;
    let naming = check_naming(naming)?;
    save_naming(tx.connection(), &naming)?;
    tx.publish(NewEvent::new("naming", Some(caller.name()), &AgentEvent::NamingChanged(naming))?)
}

use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    updates_events::{TOPIC, UpdateEvent},
    updates_store::forget_wanted,
};

/// Takes back what the user asked for, until the hub starts again. What happens by itself is another choice.
pub fn cancel_update(tx: &mut Tx<'_>, caller: Caller) -> Result<()> {
    caller.require_user()?;
    if forget_wanted(tx.connection())? {
        tx.publish(NewEvent::new(TOPIC, Some(caller.name()), &UpdateEvent::Changed {})?)?;
    }
    Ok(())
}

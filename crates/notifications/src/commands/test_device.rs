use huxflux_kernel::{DeviceId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    commands::add_device::device_not_found,
    notifications_events::NotificationEvent,
    notifications_plan::{TEST, add, publish},
    notifications_store,
};

/// Sends a notification that is about nothing, so the user sees whether it arrives.
pub fn test_device(tx: &mut Tx<'_>, caller: Caller, id: DeviceId) -> Result<()> {
    caller.require_user()?;
    notifications_store::find_device(tx.connection(), id)?.ok_or_else(device_not_found)?;
    let message = add(tx, id, tx.now().as_millisecond())?;
    notifications_store::add_about(tx.connection(), message, TEST)?;
    publish(tx, id, &NotificationEvent::DeviceTested {})
}

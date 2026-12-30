use huxflux_kernel::{DeviceId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{commands::add_device::device_not_found, notifications_plan::remove, notifications_store};

/// It gets nothing more, also not what was planned already.
pub fn remove_device(tx: &mut Tx<'_>, caller: Caller, id: DeviceId) -> Result<()> {
    caller.require_user()?;
    notifications_store::find_device(tx.connection(), id)?.ok_or_else(device_not_found)?;
    remove(tx, id)
}

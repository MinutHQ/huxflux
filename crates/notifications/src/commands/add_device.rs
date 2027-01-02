use huxflux_kernel::{ClientId, DeviceId, Error, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    notifications_events::NotificationEvent,
    notifications_model::{Device, NewDevice},
    notifications_plan::publish,
    notifications_store,
    notifications_way::Ways,
};

/// Returns the secret that the way made for it, if any. An app that adds itself again replaces its address.
pub fn add_device(
    tx: &mut Tx<'_>,
    caller: Caller,
    ways: &Ways,
    client: ClientId,
    new: NewDevice,
) -> Result<(DeviceId, Option<String>)> {
    caller.require_user()?;
    let way = ways.find(&new.way)?;
    let address = way.accept(new.address)?;
    let client = way.is_for_apps().then_some(client);
    let known = match client {
        Some(client) => notifications_store::device_of(tx.connection(), client, &new.way)?,
        None => None,
    };
    let id = known.unwrap_or_else(DeviceId::generate);
    let device = Device {
        id,
        client,
        name: check_name(&new.name)?.to_owned(),
        way: new.way,
        can_take_back: new.can_take_back,
        problem: None,
        added_at_ms: tx.now().as_millisecond(),
    };
    notifications_store::save_device(tx.connection(), &device, &address.saved)?;
    let happened =
        if known.is_some() { NotificationEvent::DeviceChanged } else { NotificationEvent::DeviceAdded };
    publish(tx, id, &happened(device))?;
    Ok((id, address.secret))
}

pub(crate) fn device_not_found() -> Error {
    Error::not_found("device_not_found", "There is no such device.")
}

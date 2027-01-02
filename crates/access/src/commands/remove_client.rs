use huxflux_kernel::{ClientId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{access_events::AccessEvent, access_store};

/// Its token stops working at once.
pub fn remove_client(tx: &mut Tx<'_>, caller: Caller, id: ClientId) -> Result<()> {
    caller.require_user()?;
    if !access_store::remove_client(tx.connection(), id)? {
        return Err(Error::not_found("client_not_found", "There is no such client."));
    }
    tx.publish(NewEvent::new(format!("client:{id}"), Some(caller.name()), &AccessEvent::ClientRemoved {})?)
}

pub const CLIENT_REMOVED: &str = "client.removed";

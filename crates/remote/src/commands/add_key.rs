use huxflux_kernel::{ClientId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tunnel::PublicKey;

use crate::{remote_queries::client_of, remote_store};

/// For an app that was paired in the hub's own network, and now wants to connect from anywhere.
pub fn add_key(tx: &mut Tx<'_>, caller: Caller, client: ClientId, key: PublicKey) -> Result<()> {
    caller.require_user()?;
    if client_of(tx.connection(), key)?.is_some_and(|owner| owner != client) {
        return Err(Error::conflict("key_in_use", "Another app has this key. Make a new one."));
    }
    remote_store::remove_key(tx.connection(), key)?;
    remote_store::save_key(tx.connection(), key, client)
}

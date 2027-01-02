use huxflux_access::{Device, create_pairing_code};
use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tunnel::{Link, PublicKey};

use crate::remote_store;

/// For a QR code that adds one app, with when it ends. `key` is the hub's own.
pub fn create_link(tx: &mut Tx<'_>, caller: Caller, key: PublicKey) -> Result<(Link, i64)> {
    let relay = remote_store::relay(tx.connection())?;
    let relay = relay.ok_or_else(|| Error::conflict("no_relay", "Choose a relay first."))?;
    let code = create_pairing_code(tx, caller, Device::Client)?;
    Ok((Link { hub: relay.hub(), relay: relay.url, key, code: code.code }, code.expires_at_ms))
}

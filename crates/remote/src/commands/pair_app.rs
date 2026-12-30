use huxflux_access::pair_client;
use huxflux_kernel::{ClientId, Result};
use huxflux_store::Tx;
use huxflux_tunnel::PublicKey;

use crate::remote_store;

/// Adds an app with a pairing code, and the key with which it has just connected. Returns its token.
pub fn pair_app(tx: &mut Tx<'_>, code: &str, name: &str, key: PublicKey) -> Result<(ClientId, String)> {
    let (client, token) = pair_client(tx, code, name)?;
    // Left over if the user removed this app earlier.
    remote_store::remove_key(tx.connection(), key)?;
    remote_store::save_key(tx.connection(), key, client)?;
    Ok((client, token))
}

use huxflux_access::rights;
use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, Result};
use huxflux_store::Tx;

use crate::{
    connections_callbacks_model::{Callback, MOST_CALLBACKS, NewCallback},
    connections_callbacks_store,
    connections_queries::progress,
};

/// Calls this address when the request changes, until it has ended. Only one that the user approved.
pub fn add_callback(
    tx: &mut Tx<'_>,
    me: ConnectionId,
    request: OutsideRequestId,
    new: &NewCallback,
) -> Result<Callback> {
    let ended = progress(tx.connection(), me, request)?.state.has_ended();
    let callback = new.read(me, request)?;
    if !rights(tx.connection(), me)?.may_call(&callback.url) {
        let text = "The user of this hub has not approved this address.";
        return Err(Error::denied("address_not_allowed", text));
    }
    if ended {
        return Err(Error::conflict("request_ended", "This has ended. Nothing more will come."));
    }
    let known = connections_callbacks_store::of_request(tx.connection(), request)?;
    if known.len() >= MOST_CALLBACKS && known.iter().all(|one| one.id != callback.id) {
        let text = format!("One request can call {MOST_CALLBACKS} addresses at most.");
        return Err(Error::conflict("too_many_callbacks", text));
    }
    connections_callbacks_store::save(tx.connection(), &callback)?;
    Ok(callback)
}

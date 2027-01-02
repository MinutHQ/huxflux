use huxflux_kernel::{ConnectionId, OutsideRequestId, Result};
use huxflux_store::Tx;

use crate::{connections_callbacks_store, connections_queries::find};

/// Does nothing if there is no such callback.
pub fn remove_callback(tx: &mut Tx<'_>, me: ConnectionId, request: OutsideRequestId, id: &str) -> Result<()> {
    find(tx.connection(), me, request)?;
    connections_callbacks_store::remove(tx.connection(), request, id)
}

use huxflux_kernel::{ConnectRequestId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    access_connect_store,
    commands::{decline_connect::announce_end, remove_connection::remove_connection},
};

/// Forgets what is too late, also a connection whose system never came for its tokens. Returns which.
pub fn end_connect_requests(tx: &mut Tx<'_>) -> Result<Vec<ConnectRequestId>> {
    let now_ms = tx.now().as_millisecond();
    let mut ended = Vec::new();
    for one in access_connect_store::all(tx.connection())? {
        if now_ms < one.request.ends_at_ms {
            continue;
        }
        access_connect_store::remove(tx.connection(), one.request.id)?;
        if one.is_open() {
            announce_end(tx, one.request.id)?;
        }
        if let Some(connection) = one.connection.filter(|_| !one.is_used) {
            // The user can have removed it by now.
            match remove_connection(tx, Caller::User, connection) {
                Err(error) if error.code() != "connection_not_found" => return Err(error),
                _ => {}
            }
        }
        ended.push(one.request.id);
    }
    Ok(ended)
}

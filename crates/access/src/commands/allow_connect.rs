use huxflux_kernel::{ConnectRequestId, ConnectionId, Error, FileHash, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    access_connect_model::TO_FETCH_MS,
    access_connect_queries::waiting,
    access_connect_store,
    access_connections_model::Rights,
    access_secrets::is_same_code,
    commands::{add_connection::add_connection, decline_connect::announce_end},
};

/// Adds the connection, whose system gets its tokens once the browser is back there. `code` is what the page in the
/// user's browser shows, so nobody can make them allow what somebody else began.
pub fn allow_connect(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ConnectRequestId,
    code: &str,
    (name, picture, rights): (&str, Option<FileHash>, Rights),
) -> Result<ConnectionId> {
    caller.require_user()?;
    let now_ms = tx.now().as_millisecond();
    if !is_same_code(&waiting(tx.connection(), id, now_ms)?.code, code) {
        let text = "This isn't the code on the page in your browser. If you have no such page, decline it.";
        return Err(Error::denied("wrong_code", text));
    }
    // Nobody gets this key.
    let (connection, _) = add_connection(tx, caller, name, picture, rights)?;
    access_connect_store::allow(tx.connection(), id, connection, now_ms + TO_FETCH_MS)?;
    announce_end(tx, id)?;
    Ok(connection)
}

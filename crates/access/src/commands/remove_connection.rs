use huxflux_kernel::{ConnectionId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{access_connections_store, commands::change_connection::connection_not_found};

pub const CONNECTION_REMOVED: &str = "connection.removed";

/// Its key stops working at once. Its name stays, so that its work still says whose it was.
pub fn remove_connection(tx: &mut Tx<'_>, caller: Caller, id: ConnectionId) -> Result<()> {
    caller.require_user()?;
    access_connections_store::find(tx.connection(), id)?.ok_or_else(connection_not_found)?;
    access_connections_store::forget_token(tx.connection(), id)?;
    tx.publish(NewEvent {
        topic: format!("connection:{id}"),
        kind: CONNECTION_REMOVED,
        actor: Some(caller.name()),
        data: serde_json::json!({}),
    })
}

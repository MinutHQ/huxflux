use huxflux_kernel::{ConnectionId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_connect_store, access_connections_store, access_events::AccessEvent,
    commands::change_connection::connection_not_found,
};

pub(crate) const CONNECTION_REMOVED: &str = "connection.removed";

/// Its key and tokens stop working at once. Its name stays, so that its work still says whose it was.
pub fn remove_connection(tx: &mut Tx<'_>, caller: Caller, id: ConnectionId) -> Result<()> {
    caller.require_user()?;
    access_connections_store::find(tx.connection(), id)?.ok_or_else(connection_not_found)?;
    access_connections_store::forget_token(tx.connection(), id)?;
    access_connect_store::sign_out(tx.connection(), id)?;
    tx.publish(NewEvent::new(
        format!("connection:{id}"),
        Some(caller.name()),
        &AccessEvent::ConnectionRemoved {},
    )?)
}

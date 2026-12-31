use huxflux_kernel::{ConnectionId, Error, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_connections_model::{OutsideAgent, Rights},
    access_connections_store,
};

pub const CONNECTION_CHANGED: &str = "connection.changed";

/// Each start reads the rights again, so they count from now on.
pub fn change_connection(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ConnectionId,
    name: &str,
    rights: Rights,
) -> Result<()> {
    caller.require_user()?;
    rights.check()?;
    let one = access_connections_store::find(tx.connection(), id)?.ok_or_else(connection_not_found)?;
    let one = OutsideAgent { name: check_name(name)?.to_owned(), rights, ..one };
    access_connections_store::save(tx.connection(), id, &one.name, &one.rights)?;
    tx.publish(NewEvent {
        topic: format!("connection:{id}"),
        kind: CONNECTION_CHANGED,
        actor: Some(caller.name()),
        data: serde_json::to_value(&one)?,
    })
}

pub(crate) fn connection_not_found() -> Error {
    Error::not_found("connection_not_found", "There is no such connection.")
}

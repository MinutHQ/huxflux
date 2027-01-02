use huxflux_kernel::{ConnectionId, Error, FileHash, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_connections_model::{OutsideAgent, Rights},
    access_connections_store,
    access_events::AccessEvent,
};

pub const CONNECTION_CHANGED: &str = "connection.changed";

/// Each start reads the rights again, and each message the name and picture, so they count from now on.
pub fn change_connection(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ConnectionId,
    name: &str,
    picture: Option<FileHash>,
    rights: Rights,
) -> Result<()> {
    caller.require_user()?;
    rights.check()?;
    let one = access_connections_store::find(tx.connection(), id)?.ok_or_else(connection_not_found)?;
    let one = OutsideAgent { name: check_name(name)?.to_owned(), picture, rights, ..one };
    access_connections_store::save(tx.connection(), &one)?;
    announce_change(tx, caller, id)
}

/// An error if it has no key any more.
pub(crate) fn announce_change(tx: &mut Tx<'_>, caller: Caller, id: ConnectionId) -> Result<()> {
    let one = access_connections_store::find(tx.connection(), id)?.ok_or_else(connection_not_found)?;
    let happened = AccessEvent::ConnectionChanged(one);
    tx.publish(NewEvent::new(format!("connection:{id}"), Some(caller.name()), &happened)?)
}

pub(crate) fn connection_not_found() -> Error {
    Error::not_found("connection_not_found", "There is no such connection.")
}

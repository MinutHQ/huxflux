use huxflux_kernel::{ConnectionId, Result, Token, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_connections_model::{OutsideAgent, Rights},
    access_connections_store,
    access_events::AccessEvent,
    commands::change_connection::connection_not_found,
};

/// Returns its key. Only the hash is saved, so it can't be shown again.
pub fn add_connection(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    rights: Rights,
) -> Result<(ConnectionId, String)> {
    let (id, key) = add(tx, caller, name, rights)?;
    announce(tx, caller, id)?;
    Ok((id, key))
}

/// Without telling apps, which the caller does once everything about it is saved.
pub(crate) fn add(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    rights: Rights,
) -> Result<(ConnectionId, String)> {
    caller.require_user()?;
    rights.check()?;
    let (id, name) = (ConnectionId::generate(), check_name(name)?.to_owned());
    let created_at_ms = tx.now().as_millisecond();
    let one = OutsideAgent { id, name, bot: None, muted: false, muted_in: Vec::new(), rights, created_at_ms };
    let key = Token::generate("connection")?;
    access_connections_store::add(tx.connection(), &one, &key.hash())?;
    Ok((id, key.reveal().to_owned()))
}

pub(crate) fn announce(tx: &mut Tx<'_>, caller: Caller, id: ConnectionId) -> Result<()> {
    let one = access_connections_store::find(tx.connection(), id)?.ok_or_else(connection_not_found)?;
    let happened = AccessEvent::ConnectionAdded(one);
    tx.publish(NewEvent::new(format!("connection:{id}"), Some(caller.name()), &happened)?)
}

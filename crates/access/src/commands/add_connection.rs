use huxflux_kernel::{ConnectionId, Result, Token, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_connections_model::{OutsideAgent, Rights},
    access_connections_store,
};

/// Returns its key. Only the hash is saved, so it can't be shown again.
pub fn add_connection(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    rights: Rights,
) -> Result<(ConnectionId, String)> {
    caller.require_user()?;
    rights.check()?;
    let (id, name) = (ConnectionId::generate(), check_name(name)?.to_owned());
    let one = OutsideAgent { id, name, rights, created_at_ms: tx.now().as_millisecond() };
    let key = Token::generate("connection")?;
    access_connections_store::add(tx.connection(), &one, &key.hash())?;
    tx.publish(NewEvent {
        topic: format!("connection:{id}"),
        kind: "connection.added",
        actor: Some(caller.name()),
        data: serde_json::to_value(&one)?,
    })?;
    Ok((id, key.reveal().to_owned()))
}

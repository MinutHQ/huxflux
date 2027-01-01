use huxflux_kernel::{ConnectionId, FileHash, Result, Token, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_connections_model::{OutsideAgent, Rights},
    access_connections_store,
    access_events::AccessEvent,
};

/// Returns its key. Only the hash is saved, so it can't be shown again.
pub fn add_connection(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    picture: Option<FileHash>,
    rights: Rights,
) -> Result<(ConnectionId, String)> {
    caller.require_user()?;
    rights.check()?;
    let (id, name) = (ConnectionId::generate(), check_name(name)?.to_owned());
    let created_at_ms = tx.now().as_millisecond();
    let one = OutsideAgent { id, name, picture, muted: false, muted_in: Vec::new(), rights, created_at_ms };
    let key = Token::generate("connection")?;
    access_connections_store::add(tx.connection(), &one, &key.hash())?;
    let happened = AccessEvent::ConnectionAdded(one);
    tx.publish(NewEvent::new(format!("connection:{id}"), Some(caller.name()), &happened)?)?;
    Ok((id, key.reveal().to_owned()))
}

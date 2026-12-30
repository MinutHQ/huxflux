use huxflux_access::clients;
use huxflux_kernel::{ClientId, Result};
use huxflux_tunnel::PublicKey;
use rusqlite::Connection;

use crate::{
    remote_model::{Overview, Relay, Remote},
    remote_store,
};

pub fn relay(connection: &Connection) -> Result<Option<Relay>> {
    remote_store::relay(connection)
}

/// The app that has this key, if it still may use the hub.
pub fn client_of(connection: &Connection, key: PublicKey) -> Result<Option<ClientId>> {
    let Some(id) = remote_store::client_of(connection, key)? else { return Ok(None) };
    Ok(clients(connection)?.iter().any(|client| client.id == id).then_some(id))
}

pub(crate) fn overview(connection: &Connection, remote: &Remote) -> Result<Overview> {
    let relay = remote_store::relay(connection)?;
    Ok(Overview {
        hub: relay.as_ref().map(Relay::hub),
        relay: relay.map(|relay| relay.url.into()),
        key: remote.identity.public(),
        state: remote.state(),
    })
}

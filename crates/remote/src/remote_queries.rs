use huxflux_access::clients;
use huxflux_kernel::{ClientId, Result};
use huxflux_tunnel::PublicKey;
use rusqlite::Connection;
use url::Url;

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

/// The relay, if the user has to sign in there before the hub can be reached.
pub fn signed_out(connection: &Connection) -> Result<Option<Url>> {
    remote_store::signed_out(connection)
}

pub(crate) fn overview(connection: &Connection, remote: &Remote) -> Result<Overview> {
    let relay = remote_store::relay(connection)?;
    let hub = relay.as_ref().map(Relay::hub);
    Ok(Overview {
        state: remote.state(hub.as_deref()),
        hub,
        account: relay.as_ref().and_then(|relay| Some(relay.signed_in.as_ref()?.account.clone())),
        relay: relay.map(|relay| relay.url.into()),
        key: remote.identity.public(),
    })
}

use huxflux_access::clients;
use huxflux_kernel::{ClientId, Error, MachineId, Result};
use huxflux_tunnel::{PublicKey, WayToHub};
use rusqlite::Connection;
use url::Url;

use crate::{
    remote_model::{Overview, Relay, Remote},
    remote_outside_model::Outside,
    remote_outside_store as saved, remote_store,
};

pub fn relay(connection: &Connection) -> Result<Option<Relay>> {
    remote_store::relay(connection)
}

/// The app that has this key, if it still may use the hub.
pub fn client_of(connection: &Connection, key: PublicKey) -> Result<Option<ClientId>> {
    let Some(id) = remote_store::client_of(connection, key)? else { return Ok(None) };
    Ok(clients(connection)?.iter().any(|client| client.id == id).then_some(id))
}

/// How `machine` can reach this hub from elsewhere. An error says what the user can do.
pub fn way_to_hub(connection: &Connection, remote: &Remote, machine: MachineId) -> Result<WayToHub> {
    let missing = |text: &str| Error::conflict("hub_out_of_reach", text);
    let relay = remote_store::relay(connection)?.ok_or_else(|| {
        missing("Nothing outside can reach this hub. Choose a relay first, or give it an address.")
    })?;
    if remote_store::signed_out(connection)?.is_some() {
        return Err(missing("Nothing outside can reach this hub. Sign in to its relay first."));
    }
    let pass = relay.signed_in.is_some().then(|| relay.pass(machine));
    Ok(WayToHub { hub: relay.hub(), relay: relay.url, key: remote.identity.public(), pass })
}

/// The relay, if the user has to sign in there before the hub can be reached.
pub fn signed_out(connection: &Connection) -> Result<Option<Url>> {
    remote_store::signed_out(connection)
}

/// How agents outside reach this hub, at `now_ms`.
pub fn outside(connection: &Connection, remote: &Remote, now_ms: i64) -> Result<Outside> {
    let (setting, certificates) = (saved::setting(connection)?, saved::certificates(connection)?);
    Ok(remote.doorway.overview(setting, certificates, now_ms))
}

pub(crate) fn overview(connection: &Connection, remote: &Remote, now_ms: i64) -> Result<Overview> {
    let relay = remote_store::relay(connection)?;
    let hub = relay.as_ref().map(Relay::hub);
    Ok(Overview {
        state: remote.state(hub.as_deref()),
        hub,
        account: relay.as_ref().and_then(|relay| Some(relay.signed_in.as_ref()?.account.clone())),
        relay: relay.map(|relay| relay.url.into()),
        key: remote.identity.public(),
        outside: outside(connection, remote, now_ms)?,
    })
}

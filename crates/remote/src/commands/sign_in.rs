use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tunnel::SignedIn;
use serde_json::json;

use crate::{commands::use_relay::RELAY_SET, remote_store};

/// Keeps the hub signed in to its relay. `hub` is where apps found it when the sign-in started.
pub fn sign_in(tx: &mut Tx<'_>, caller: Caller, hub: &str, signed_in: SignedIn) -> Result<()> {
    caller.require_user()?;
    let relay = remote_store::relay(tx.connection())?.filter(|relay| relay.hub() == hub);
    let mut relay = relay
        .ok_or_else(|| Error::conflict("relay_changed", "Another relay was chosen. Sign in to that one."))?;
    relay.signed_in = Some(signed_in);
    remote_store::save_relay(tx.connection(), Some(&relay))?;
    tx.publish(NewEvent {
        topic: "remote".into(),
        kind: RELAY_SET,
        actor: Some(caller.name()),
        data: json!({ "relay": relay.url }),
    })
}

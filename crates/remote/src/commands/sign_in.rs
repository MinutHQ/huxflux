use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tunnel::SignedIn;
use serde_json::json;

use crate::{commands::use_relay::RELAY_SET, remote_model::Relay, remote_store};

/// Keeps the hub signed in to its relay. `to` is the relay for which the sign-in started.
/// Returns false if another one was chosen since. Then the new sign-in ends.
pub fn sign_in(tx: &mut Tx<'_>, caller: Caller, to: &Relay, signed_in: SignedIn) -> Result<bool> {
    caller.require_user()?;
    let chosen = remote_store::relay(tx.connection())?.filter(|relay| relay.token == to.token);
    let Some(mut relay) = chosen else {
        remote_store::end_sign_in(tx.connection(), &to.url, &signed_in.refresh, tx.now())?;
        return Ok(false);
    };
    if let Some(before) = relay.signed_in.replace(signed_in) {
        remote_store::end_sign_in(tx.connection(), &relay.url, &before.refresh, tx.now())?;
    }
    remote_store::save_relay(tx.connection(), Some(&relay))?;
    tx.publish(NewEvent {
        topic: "remote".into(),
        kind: RELAY_SET,
        actor: Some(caller.name()),
        data: json!({ "relay": relay.url }),
    })?;
    Ok(true)
}

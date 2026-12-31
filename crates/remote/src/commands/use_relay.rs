use huxflux_kernel::{Result, Token};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    remote_model::{Relay, check_url},
    remote_outside_store::forget_outside,
    remote_store,
};

pub(crate) const RELAY_SET: &str = "remote.relay_set";

/// `None` ends all access from elsewhere at once. Another relay gets another token, and never the old one. The web address
/// for agents outside ends too, because the user turned it on for the relay before.
pub fn use_relay(tx: &mut Tx<'_>, caller: Caller, url: Option<&str>) -> Result<()> {
    caller.require_user()?;
    let url = url.map(check_url).transpose()?;
    let before = remote_store::relay(tx.connection())?;
    if before.as_ref().map(|relay| &relay.url) == url.as_ref() {
        return Ok(());
    }
    if let Some(Relay { url, signed_in: Some(signed_in), .. }) = &before {
        remote_store::end_sign_in(tx.connection(), url, &signed_in.refresh, tx.now())?;
    }
    let relay = match url {
        Some(url) => Some(Relay { url, token: Token::generate("hub")?.reveal().to_owned(), signed_in: None }),
        None => None,
    };
    remote_store::save_relay(tx.connection(), relay.as_ref())?;
    forget_outside(tx.connection())?;
    tx.publish(NewEvent {
        topic: "remote".into(),
        kind: RELAY_SET,
        actor: Some(caller.name()),
        data: json!({ "relay": relay.map(|relay| relay.url) }),
    })
}

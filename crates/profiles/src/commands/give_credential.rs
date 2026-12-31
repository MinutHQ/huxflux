use huxflux_kernel::{CredentialId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    profiles_credentials_store::{credential, give, take_back},
    profiles_given::GivenTo,
};

/// Lets more agents use it. It is still sent only to its own hosts.
pub fn give_credential(tx: &mut Tx<'_>, caller: Caller, id: CredentialId, to: GivenTo) -> Result<()> {
    caller.require_user()?;
    credential(tx.connection(), id)?;
    if !give(tx.connection(), id, to)? {
        return Ok(());
    }
    tell(tx, caller, "credential.given", id, to)
}

/// They can't use it from their next turn on, or at once in a sandbox. Those whose profile has it still can.
pub fn take_back_credential(tx: &mut Tx<'_>, caller: Caller, id: CredentialId, from: GivenTo) -> Result<()> {
    caller.require_user()?;
    if take_back(tx.connection(), id, from)? {
        tell(tx, caller, "credential.taken_back", id, from)
    } else {
        Ok(())
    }
}

fn tell(tx: &mut Tx<'_>, caller: Caller, kind: &'static str, id: CredentialId, who: GivenTo) -> Result<()> {
    let data = serde_json::json!({ "id": id, "who": who.to_string() });
    tx.publish(NewEvent { topic: "profiles".into(), kind, actor: Some(caller.name()), data })
}

use huxflux_kernel::{CredentialId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    profiles_credentials_store::{credential, give},
    profiles_given::GivenTo,
};

/// Lets more agents use it. It is still sent only to its own hosts.
pub fn give_credential(tx: &mut Tx<'_>, caller: Caller, id: CredentialId, to: GivenTo) -> Result<()> {
    caller.require_user()?;
    credential(tx.connection(), id)?;
    if !give(tx.connection(), id, to)? {
        return Ok(());
    }
    let data = serde_json::json!({ "id": id, "to": to.to_string() });
    let (topic, kind) = ("profiles".into(), "credential.given");
    tx.publish(NewEvent { topic, kind, actor: Some(caller.name()), data })
}

use huxflux_kernel::{CredentialId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{profiles_credentials_store::remove, profiles_store::profiles};

pub fn remove_credential(tx: &mut Tx<'_>, caller: Caller, id: CredentialId) -> Result<()> {
    caller.require_user()?;
    let all = profiles(tx.connection())?;
    if let Some((_, profile)) = all.iter().find(|(_, profile)| profile.credentials.contains(&id)) {
        let text = format!("The profile \"{}\" still uses it. Take it out there first.", profile.name);
        return Err(Error::conflict("credential_in_use", text));
    }
    if !remove(tx.connection(), id)? {
        return Ok(());
    }
    let (topic, data) = ("profiles".into(), serde_json::json!({ "id": id }));
    tx.publish(NewEvent { topic, kind: "credential.removed", actor: Some(caller.name()), data })
}

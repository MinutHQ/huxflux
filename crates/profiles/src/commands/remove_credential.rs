use huxflux_kernel::{CredentialId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    commands::create_profile::save, profiles_credentials_store::remove, profiles_events::ProfileEvent,
    profiles_store::profiles,
};

/// Also takes it out of every profile, because whoever deletes it is in a hurry. Says whether there was one.
pub fn remove_credential(tx: &mut Tx<'_>, caller: Caller, id: CredentialId) -> Result<bool> {
    caller.require_user()?;
    for (profile, mut content) in profiles(tx.connection())? {
        if content.credentials.contains(&id) {
            content.credentials.retain(|one| *one != id);
            save(tx, caller, profile, content, |id, content| ProfileEvent::ProfileChanged { id, content })?;
        }
    }
    if !remove(tx.connection(), id)? {
        return Ok(false);
    }
    tx.publish(NewEvent::new("profiles", Some(caller.name()), &ProfileEvent::CredentialRemoved { id })?)?;
    Ok(true)
}

use huxflux_kernel::{CredentialId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    profiles_credentials_store::{credential, give, take_back},
    profiles_events::ProfileEvent,
    profiles_given::GivenTo,
};

/// Lets more agents use it. It is still sent only to its own hosts.
pub fn give_credential(tx: &mut Tx<'_>, caller: Caller, id: CredentialId, to: GivenTo) -> Result<()> {
    caller.require_user()?;
    credential(tx.connection(), id)?;
    if !give(tx.connection(), id, to)? {
        return Ok(());
    }
    tell(tx, caller, &ProfileEvent::CredentialGiven { id, who: to.to_string() })
}

/// They can't use it from their next turn on, or at once in a sandbox. Those whose profile has it still can.
pub fn take_back_credential(tx: &mut Tx<'_>, caller: Caller, id: CredentialId, from: GivenTo) -> Result<()> {
    caller.require_user()?;
    if take_back(tx.connection(), id, from)? {
        tell(tx, caller, &ProfileEvent::CredentialTakenBack { id, who: from.to_string() })
    } else {
        Ok(())
    }
}

fn tell(tx: &mut Tx<'_>, caller: Caller, happened: &ProfileEvent) -> Result<()> {
    tx.publish(NewEvent::new("profiles", Some(caller.name()), happened)?)
}

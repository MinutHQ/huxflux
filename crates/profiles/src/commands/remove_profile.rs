use huxflux_kernel::{Error, ProfileId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{profiles_events::ProfileEvent, profiles_store};

pub fn remove_profile(tx: &mut Tx<'_>, caller: Caller, id: ProfileId) -> Result<()> {
    caller.require_user()?;
    if profiles_store::profile(tx.connection(), id)?.is_none() {
        return Ok(());
    }
    // Otherwise its agents would get other limits without anyone having chosen those.
    if profiles_store::is_used(tx.connection(), id)? {
        return Err(Error::conflict(
            "profile_in_use",
            "Someone still has this profile. Give them another one first.",
        ));
    }
    profiles_store::remove_profile(tx.connection(), id)?;
    tx.publish(NewEvent::new("profiles", Some(caller.name()), &ProfileEvent::ProfileRemoved { id })?)
}

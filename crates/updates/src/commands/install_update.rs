use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    updates_events::{TOPIC, UpdateEvent},
    updates_going::Updates,
    updates_model::{InstallUpdate, Wanted},
    updates_store::{found, save_wanted},
};

/// Also for machines that still wait, if the hub has this version already.
pub fn install_update(
    tx: &mut Tx<'_>,
    caller: Caller,
    updates: &Updates,
    InstallUpdate { version, when }: InstallUpdate,
) -> Result<()> {
    caller.require_user()?;
    if let Some(why) = updates.cannot() {
        return Err(Error::conflict("cannot_update", why));
    }
    let newest = found(tx.connection())?.and_then(|found| Some(found.release?.version));
    let newest = newest.filter(|newest| newest >= updates.version());
    let Some(wanted) = newest.filter(|newest| newest.to_string() == version) else {
        return Err(Error::conflict(
            "another_version",
            "This isn't the newest version any more. Look again.",
        ));
    };
    let at_ms = tx.now().as_millisecond();
    save_wanted(tx.connection(), &Wanted { version: wanted, when, at_ms })?;
    tx.publish(NewEvent::new(TOPIC, Some(caller.name()), &UpdateEvent::Changed {})?)
}

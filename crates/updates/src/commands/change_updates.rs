use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    updates_events::{TOPIC, UpdateEvent},
    updates_model::{ChangeUpdates, Choices},
    updates_store::{choices, save_choices},
};

pub fn change_updates(tx: &mut Tx<'_>, caller: Caller, change: ChangeUpdates) -> Result<()> {
    caller.require_user()?;
    let before = choices(tx.connection())?;
    let after = Choices {
        channel: change.channel.or(before.channel),
        automatic: change.automatic.or(before.automatic),
    };
    if after == before {
        return Ok(());
    }
    save_choices(tx.connection(), after)?;
    tx.publish(NewEvent::new(TOPIC, Some(caller.name()), &UpdateEvent::Changed {})?)
}

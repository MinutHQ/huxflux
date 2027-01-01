use huxflux_kernel::{Result, SandboxId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    sandboxes_events::SandboxEvent,
    sandboxes_model::Sandbox,
    sandboxes_queries,
    sandboxes_saving::{Saving, SavingChoice},
    sandboxes_store,
};

/// What happens to unfinished work in one sandbox.
pub fn set_saving(tx: &mut Tx<'_>, caller: Caller, id: SandboxId, saving: SavingChoice) -> Result<()> {
    caller.require_user()?;
    let sandbox = sandboxes_queries::found(tx.connection(), id)?;
    let changed = Sandbox { saving, ..sandbox };
    sandboxes_queries::save(tx, SandboxEvent::Checked, Some(caller.name()), &changed)
}

/// What happens to it in all sandboxes that have no choice of their own.
pub fn set_saving_for_all(tx: &mut Tx<'_>, caller: Caller, saving: Saving) -> Result<()> {
    caller.require_user()?;
    sandboxes_store::set_saving(tx.connection(), saving)?;
    let (topic, actor) = (crate::TOPIC, Some(caller.name()));
    tx.publish(NewEvent::new(topic, actor, &SandboxEvent::SavingChanged(saving))?)
}

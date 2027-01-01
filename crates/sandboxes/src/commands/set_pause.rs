use huxflux_kernel::{Error, Result, SandboxId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    sandboxes_events::SandboxEvent, sandboxes_kind::Kinds, sandboxes_model::Sandbox, sandboxes_queries,
};

/// After how many minutes without any work it is paused. Without a number, never.
pub fn set_pause(
    tx: &mut Tx<'_>,
    caller: Caller,
    kinds: &Kinds,
    id: SandboxId,
    minutes: Option<u32>,
) -> Result<()> {
    caller.require_user()?;
    let sandbox = sandboxes_queries::found(tx.connection(), id)?;
    let abilities = kinds.find(&sandbox.kind)?.abilities();
    if minutes.is_some() && !abilities.can_pause() {
        let text = "Only a sandbox at a cloud service is paused. This one costs nothing while it runs.";
        return Err(Error::conflict("cannot_pause", text));
    }
    let changed = Sandbox { pause_minutes: abilities.pause(minutes)?, ..sandbox };
    sandboxes_queries::save(tx, SandboxEvent::Checked, Some(caller.name()), &changed)
}

use huxflux_kernel::{MachineId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    sandboxes_events::SandboxEvent, sandboxes_model::Stage, sandboxes_queries::save, sandboxes_store,
};

/// Starts the sandbox that is this machine if it was paused. Returns whether it is on its way. One that the user
/// stopped stays stopped.
pub fn wake_sandbox(tx: &mut Tx<'_>, caller: Caller, machine: MachineId) -> Result<bool> {
    caller.require_user()?;
    let Some(one) = sandboxes_store::on_machine(tx.connection(), machine)? else { return Ok(false) };
    match one.stage {
        Stage::Paused => {
            save(tx, SandboxEvent::Waking, Some(caller.name()), &one.waking().with_full_time())?;
            Ok(true)
        }
        Stage::Waking => Ok(true),
        _ => Ok(false),
    }
}

/// The user has just sent work there. One that is paused or wakes then gets its full time, but only what it had left if
/// somebody else wakes it. So agents alone can't keep it awake for ever.
pub fn note_user(tx: &mut Tx<'_>, machine: MachineId) -> Result<()> {
    let Some(one) = sandboxes_store::on_machine(tx.connection(), machine)? else { return Ok(()) };
    let full = one.clone().with_full_time();
    if !matches!(one.stage, Stage::Paused | Stage::Waking) || full == one {
        return Ok(());
    }
    save(tx, SandboxEvent::Changed, Some(Caller::User.name()), &full)
}

use huxflux_kernel::{Result, SandboxId};
use huxflux_machines::remove_machine;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    sandboxes_model::{Sandbox, Stage},
    sandboxes_queries::save,
    sandboxes_store,
};

/// Its work is saved first, unless the user has seen what is at risk and discards it.
pub fn remove_sandbox(tx: &mut Tx<'_>, caller: Caller, id: SandboxId, discard_work: bool) -> Result<()> {
    caller.require_user()?;
    let Some(sandbox) = sandboxes_store::find(tx.connection(), id)? else { return Ok(()) };
    if discard_work || sandbox.stage == Stage::Removed {
        return let_go(tx, sandbox);
    }
    let leaving = Sandbox { stage: Stage::Leaving, problem: None, at_risk: None, ..sandbox };
    save(tx, "sandbox.leaving", Some(caller.name()), &leaving)
}

/// With its machine at once. It stays in the list until the service has deleted what is left of it, because until then
/// it can cost money.
pub(crate) fn let_go(tx: &mut Tx<'_>, sandbox: Sandbox) -> Result<()> {
    match remove_machine(tx, Caller::User, sandbox.machine) {
        // The user can remove a machine by itself.
        Err(error) if error.code() != "machine_not_found" => return Err(error),
        _ => {}
    }
    let removed =
        Sandbox { is_wanted: false, stage: Stage::Removed, problem: None, at_risk: None, ..sandbox };
    save(tx, "sandbox.removing", Some(Caller::User.name()), &removed)
}

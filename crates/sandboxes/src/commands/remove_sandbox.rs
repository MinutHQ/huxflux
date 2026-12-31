use huxflux_kernel::{Result, SandboxId};
use huxflux_machines::remove_machine;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    sandboxes_model::{Sandbox, Stage},
    sandboxes_queries::save,
    sandboxes_store,
};

/// With its machine at once. It stays in the list until the service has deleted what is left of it, because until then
/// it can cost money.
pub fn remove_sandbox(tx: &mut Tx<'_>, caller: Caller, id: SandboxId) -> Result<()> {
    caller.require_user()?;
    let Some(sandbox) = sandboxes_store::find(tx.connection(), id)? else { return Ok(()) };
    match remove_machine(tx, caller, sandbox.machine) {
        // The user can remove a machine by itself.
        Err(error) if error.code() != "machine_not_found" => return Err(error),
        _ => {}
    }
    let removed = Sandbox { is_wanted: false, stage: Stage::Removed, problem: None, ..sandbox };
    save(tx, "sandbox.removing", Some(caller.name()), &removed)
}

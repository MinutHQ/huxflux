use huxflux_kernel::{Result, SandboxId};
use huxflux_machines::remove_machine;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::sandboxes_store;

/// With its machine at once. The service deletes what is in it.
pub fn remove_sandbox(tx: &mut Tx<'_>, caller: Caller, id: SandboxId) -> Result<()> {
    caller.require_user()?;
    let Some(sandbox) = sandboxes_store::find(tx.connection(), id)? else { return Ok(()) };
    sandboxes_store::remove(tx.connection(), id)?;
    match remove_machine(tx, caller, sandbox.machine) {
        // The user can remove a machine by itself.
        Err(error) if error.code() != "machine_not_found" => return Err(error),
        _ => {}
    }
    let (topic, data) = ("sandboxes".into(), serde_json::json!({ "id": id }));
    tx.publish(NewEvent { topic, kind: "sandbox.removed", actor: Some(caller.name()), data })
}

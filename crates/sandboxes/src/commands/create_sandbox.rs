use huxflux_kernel::{Result, SandboxId};
use huxflux_machines::add_machine;
use huxflux_policy::Caller;
use huxflux_profiles::limits_of_sandbox;
use huxflux_store::Tx;

use crate::{
    sandboxes_kind::Kinds,
    sandboxes_model::{NewSandbox, Sandbox},
    sandboxes_queries::save,
};

/// Saves what is wanted. The service then makes it.
pub fn create_sandbox(tx: &mut Tx<'_>, caller: Caller, kinds: &Kinds, new: NewSandbox) -> Result<SandboxId> {
    caller.require_user()?;
    let NewSandbox { name, kind, image, profile } = new.checked()?;
    kinds.find(&kind)?;
    limits_of_sandbox(tx.connection(), profile)?;
    let (id, machine) = (SandboxId::generate(), add_machine(tx, caller, &name)?);
    let one = Sandbox {
        id,
        machine,
        name,
        kind,
        image,
        profile,
        is_wanted: true,
        is_running: false,
        problem: None,
    };
    save(tx, "sandbox.created", Some(caller.name()), &one)?;
    Ok(id)
}

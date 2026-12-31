use huxflux_kernel::{Error, Result, SandboxId};
use huxflux_machines::remove_machine;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    commands::decide_unknown::decide,
    sandboxes_model::{Fate, Sandbox, Stage},
    sandboxes_queries::save,
    sandboxes_store, sandboxes_unknown_store,
};

/// Its work is saved first, unless the user has seen what is at risk and discards it.
pub fn remove_sandbox(tx: &mut Tx<'_>, caller: Caller, id: SandboxId, discard_work: bool) -> Result<()> {
    caller.require_user()?;
    let Some(sandbox) = sandboxes_store::find(tx.connection(), id)? else {
        return remove_unknown(tx, id, discard_work);
    };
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

/// Its runner knows another hub, or none, so nothing in it can be saved from here.
fn remove_unknown(tx: &mut Tx<'_>, id: SandboxId, discard_work: bool) -> Result<()> {
    let Some(one) = sandboxes_unknown_store::find(tx.connection(), id)?.filter(|one| one.is_there) else {
        return Ok(());
    };
    if !discard_work && one.fate != Fate::Deleted {
        let text = "This hub doesn't know this sandbox, so it can't save the work in it. Delete it with its work, or \
                    keep it.";
        return Err(Error::conflict("work_at_risk", text));
    }
    decide(tx, id, Fate::Deleted).map(drop)
}

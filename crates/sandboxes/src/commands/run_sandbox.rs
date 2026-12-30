use huxflux_kernel::{Result, SandboxId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{sandboxes_model::Sandbox, sandboxes_queries};

/// Starts or stops it. Its files stay when it is stopped.
pub fn run_sandbox(tx: &mut Tx<'_>, caller: Caller, id: SandboxId, is_wanted: bool) -> Result<()> {
    caller.require_user()?;
    let sandbox = sandboxes_queries::found(tx.connection(), id)?;
    let changed = Sandbox { is_wanted, problem: None, ..sandbox };
    sandboxes_queries::save(tx, "sandbox.changed", Some(caller.name()), &changed)
}

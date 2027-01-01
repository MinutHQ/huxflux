use huxflux_kernel::{Result, SandboxId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    sandboxes_events::SandboxEvent,
    sandboxes_model::{Sandbox, Stage},
    sandboxes_queries,
};

/// Starts or stops it. Starting one that runs already gives it its full time again.
pub fn run_sandbox(tx: &mut Tx<'_>, caller: Caller, id: SandboxId, is_wanted: bool) -> Result<()> {
    caller.require_user()?;
    let sandbox = sandboxes_queries::found(tx.connection(), id)?;
    let changed = Sandbox {
        is_wanted,
        problem: None,
        // While it is being stopped, the end that the user allowed still counts.
        ends_at_ms: sandbox.ends_at_ms.filter(|_| !is_wanted),
        left_ms: None,
        stage: Stage::Usual,
        at_risk: None,
        ..sandbox
    };
    sandboxes_queries::save(tx, SandboxEvent::Changed, Some(caller.name()), &changed)
}

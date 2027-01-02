use huxflux_kernel::{ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_model::{Gate, check_gates},
    tasks_store,
};

/// Counts for the next check of every task in the project that has no gates of its own.
///
/// Without this, the user would have to review everything that a leader plans, since agents can't choose gates.
pub fn set_project_gates(tx: &mut Tx<'_>, caller: Caller, project: ProjectId, gates: &[Gate]) -> Result<()> {
    caller.require_user()?;
    check_gates(gates)?;
    tasks_store::save_project_gates(tx.connection(), project, gates)
}

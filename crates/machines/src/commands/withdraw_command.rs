use huxflux_kernel::{CommandId, MachineId, Result};
use huxflux_store::Tx;

use crate::machines_store;

/// Only for a command whose machine can't have it any more, such as one in a sandbox that is gone. No answer comes then.
pub fn withdraw_command(tx: &Tx<'_>, machine: MachineId, id: CommandId) -> Result<()> {
    machines_store::finish_command(tx.connection(), machine, id)
}

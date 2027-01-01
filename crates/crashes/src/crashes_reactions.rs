use huxflux_kernel::{MachineId, Result};
use huxflux_machines::Listener;
use huxflux_protocol::{CRASH_REPORTED, RunnerEvent};
use huxflux_store::Tx;

use crate::{commands::save_crash::save_crash, crashes_model::Here};

/// Saves the reports of other machines, and leaves everything else to `first`.
pub struct CrashesListener<L> {
    pub first: L,
    pub here: Here,
}

impl<L: Listener> Listener for CrashesListener<L> {
    fn received(&self, tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()> {
        if event.kind != CRASH_REPORTED {
            return self.first.received(tx, machine, event);
        }
        let report = self.here.clean(event.content()?, tx.connection());
        save_crash(tx, Some(machine), report)
    }
}

use huxflux_kernel::{MachineId, Result};
use huxflux_protocol::KnownHarnesses;
use huxflux_store::{NewEvent, Tx};

use crate::machines_store;

/// Runners report them each time they connect, so nothing is published if they are the same.
pub(crate) fn save_harnesses(tx: &mut Tx<'_>, machine: MachineId, known: &KnownHarnesses) -> Result<()> {
    if !machines_store::save_harnesses(tx.connection(), machine, &known.harnesses)? {
        return Ok(());
    }
    tx.publish(NewEvent {
        topic: format!("machine:{machine}"),
        kind: "machine.harnesses_changed",
        actor: None,
        data: serde_json::to_value(known)?,
    })
}

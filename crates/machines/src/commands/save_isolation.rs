use huxflux_kernel::{MachineId, Result};
use huxflux_protocol::KnownIsolation;
use huxflux_store::{NewEvent, Tx};

use crate::{machines_events::MachineEvent, machines_store};

/// Reported after each connect, like the harnesses.
pub(crate) fn save_isolation(tx: &mut Tx<'_>, machine: MachineId, known: &KnownIsolation) -> Result<()> {
    if !machines_store::save_isolation(tx.connection(), machine, &known.ways)? {
        return Ok(());
    }
    tx.publish(NewEvent::new(
        format!("machine:{machine}"),
        None,
        &MachineEvent::IsolationChanged(known.clone()),
    )?)
}

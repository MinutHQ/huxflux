use huxflux_kernel::{MachineId, Result};
use huxflux_store::{NewEvent, Tx};

use crate::machines_store;

pub(crate) fn disconnect(tx: &mut Tx<'_>, machine: MachineId, connection: u64) -> Result<()> {
    match machines_store::link(tx.connection(), machine)? {
        Some(link) if link.connected && link.connection == connection => mark_disconnected(tx, machine),
        _ => Ok(()),
    }
}

/// Call this when the hub starts: after a crash, machines are still saved as connected.
pub fn disconnect_all(tx: &mut Tx<'_>) -> Result<()> {
    for machine in machines_store::machines(tx.connection())? {
        if machine.connected {
            mark_disconnected(tx, machine.id)?;
        }
    }
    Ok(())
}

fn mark_disconnected(tx: &mut Tx<'_>, machine: MachineId) -> Result<()> {
    machines_store::save_disconnected(tx.connection(), machine, tx.now())?;
    tx.publish(NewEvent {
        topic: format!("machine:{machine}"),
        kind: "machine.disconnected",
        actor: None,
        data: serde_json::json!({}),
    })
}

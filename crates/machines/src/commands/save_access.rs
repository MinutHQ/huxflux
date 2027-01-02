use huxflux_kernel::{MachineId, Result};
use huxflux_protocol::KnownAccess;
use huxflux_store::{NewEvent, Tx};

use crate::{machines_events::MachineEvent, machines_queries::without_browser_warning, machines_store};

/// Reported after each connect, like the harnesses.
pub(crate) fn save_access(tx: &mut Tx<'_>, machine: MachineId, known: &KnownAccess) -> Result<()> {
    if !machines_store::save_access(tx.connection(), machine, &known.ways)? {
        return Ok(());
    }
    let mut known = known.clone();
    if machines_store::is_browser_warning_seen(tx.connection())? {
        without_browser_warning(&mut known.ways);
    }
    tx.publish(NewEvent::new(format!("machine:{machine}"), None, &MachineEvent::AccessChanged(known))?)
}

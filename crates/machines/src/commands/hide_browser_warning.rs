use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{machines_events::MachineEvent, machines_queries::machines, machines_store};

/// For all machines and devices, because it says the same everywhere.
pub fn hide_browser_warning(tx: &mut Tx<'_>, caller: Caller) -> Result<()> {
    caller.require_user()?;
    let mut shown = machines(tx.connection())?;
    shown.retain(|machine| machine.access.iter().any(|way| way.browser_warning.is_some()));
    if !machines_store::save_browser_warning_seen(tx.connection(), tx.now())? {
        return Ok(());
    }
    for machine in shown {
        let topic = format!("machine:{}", machine.id);
        tx.publish(NewEvent::new(topic, Some(caller.name()), &MachineEvent::BrowserWarningHidden {})?)?;
    }
    Ok(())
}

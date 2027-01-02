use huxflux_kernel::{CrashId, Result};
use huxflux_machines::{machines, send_command};
use huxflux_policy::Caller;
use huxflux_protocol::{FORGET_CRASH, ForgetCrash};
use huxflux_store::{NewEvent, Tx};

use crate::{crashes_events::CrashEvent, crashes_queries::crash, crashes_store};

/// Also on the machine where it was saved, once that is connected. The caller deletes the file of this computer.
pub fn delete_crash(tx: &mut Tx<'_>, caller: Caller, id: CrashId) -> Result<()> {
    caller.require_user()?;
    let machine = crash(tx.connection(), id)?.machine;
    crashes_store::delete(tx.connection(), id)?;
    let is_there = |id| Ok::<_, huxflux_kernel::Error>(machines(tx.connection())?.iter().any(|m| m.id == id));
    if let Some(machine) = machine
        && is_there(machine)?
    {
        send_command(tx, machine, FORGET_CRASH, serde_json::to_value(ForgetCrash { id })?)?;
    }
    tx.publish(NewEvent::new(format!("crash:{id}"), None, &CrashEvent::Deleted {})?)
}

use huxflux_kernel::{MachineId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{machines_accounts::no_machine, machines_events::MachineEvent, machines_store};

/// Only what people see. The machine doesn't know its name.
pub fn rename_machine(tx: &mut Tx<'_>, caller: Caller, id: MachineId, name: &str) -> Result<()> {
    caller.require_user()?;
    let name = check_name(name)?;
    machines_store::machine_with_id(tx.connection(), id)?.ok_or_else(no_machine)?;
    if !machines_store::save_name(tx.connection(), id, name)? {
        return Ok(());
    }
    let event = MachineEvent::Renamed { name: name.into() };
    tx.publish(NewEvent::new(format!("machine:{id}"), Some(caller.name()), &event)?)
}

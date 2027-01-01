use huxflux_kernel::{CommandId, Error, MachineId, Result};
use huxflux_protocol::RunnerCommand;
use huxflux_store::{NewEvent, Tx};
use serde_json::Value;

use crate::{machines_events::MachineEvent, machines_store};

/// Saved with the change that needs it, and sent until the machine reports that it is done.
pub fn send_command(tx: &mut Tx<'_>, machine: MachineId, kind: &str, data: Value) -> Result<CommandId> {
    if machines_store::link(tx.connection(), machine)?.is_none() {
        return Err(Error::not_found("machine_not_found", "There is no such machine."));
    }
    let command = RunnerCommand { id: CommandId::generate(), kind: kind.into(), data };
    machines_store::add_command(tx.connection(), machine, &command)?;
    tx.publish(NewEvent::new(
        format!("machine:{machine}"),
        None,
        &MachineEvent::CommandQueued { id: command.id, kind: kind.into() },
    )?)?;
    Ok(command.id)
}

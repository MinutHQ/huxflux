use huxflux_kernel::{Error, MachineId, Result};
use huxflux_protocol::{
    CHROME_CHANGED, COMMAND_DONE, COMMAND_FAILED, HARNESSES, MACHINE_ACCESS, RunnerEvent,
};
use huxflux_store::{NewEvent, Tx};

use crate::{
    commands::{save_access::save_access, save_harnesses::save_harnesses},
    machines_connection::Listener,
    machines_events::MachineEvent,
    machines_store,
};

/// Saves what the events cause together with the number of the last one, so none counts twice.
pub(crate) fn receive_events(
    tx: &mut Tx<'_>,
    listener: &dyn Listener,
    machine: MachineId,
    connection: u64,
    events: &[RunnerEvent],
) -> Result<u64> {
    let saved = last_event(tx, machine, connection)?;
    let mut last = saved;
    for event in events {
        if event.seq <= last {
            continue;
        }
        finish_command(tx, machine, event)?;
        match event.kind.as_str() {
            HARNESSES => save_harnesses(tx, machine, &event.content()?)?,
            MACHINE_ACCESS => save_access(tx, machine, &event.content()?)?,
            CHROME_CHANGED => {
                let event =
                    NewEvent::new(format!("machine:{machine}"), None, &MachineEvent::ChromeChanged {})?;
                tx.publish(event)?;
            }
            _ => {}
        }
        listener.received(tx, machine, event)?;
        last = event.seq;
    }
    if last > saved {
        machines_store::save_last_event(tx.connection(), machine, last)?;
    }
    Ok(last)
}

/// Moves past an event the hub can't accept, or it would block every later one.
pub(crate) fn skip_event(
    tx: &mut Tx<'_>,
    machine: MachineId,
    connection: u64,
    event: &RunnerEvent,
    reason: &str,
) -> Result<u64> {
    let last = last_event(tx, machine, connection)?;
    if event.seq <= last {
        return Ok(last);
    }
    finish_command(tx, machine, event)?;
    machines_store::save_last_event(tx.connection(), machine, event.seq)?;
    tx.publish(NewEvent::new(
        format!("machine:{machine}"),
        None,
        &MachineEvent::EventSkipped { seq: event.seq, kind: event.kind.clone(), reason: reason.into() },
    )?)?;
    Ok(event.seq)
}

fn finish_command(tx: &Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()> {
    match (event.command, event.kind.as_str()) {
        (Some(command), COMMAND_DONE | COMMAND_FAILED) => {
            machines_store::finish_command(tx.connection(), machine, command)
        }
        _ => Ok(()),
    }
}

fn last_event(tx: &Tx<'_>, machine: MachineId, connection: u64) -> Result<u64> {
    let Some(link) = machines_store::link(tx.connection(), machine)? else {
        return Err(Error::conflict(MACHINE_REMOVED, "This machine was removed from the hub."));
    };
    if !link.connected || link.connection != connection {
        return Err(Error::conflict(CONNECTION_ENDED, "Another connection took over."));
    }
    Ok(link.last_event)
}

pub(crate) const MACHINE_REMOVED: &str = "machine_removed";
pub(crate) const CONNECTION_ENDED: &str = "connection_ended";

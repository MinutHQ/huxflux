use huxflux_kernel::{Error, MachineId, Result};
use huxflux_protocol::{COMMAND_DONE, COMMAND_FAILED, HARNESSES, ISOLATION, RunnerEvent};
use huxflux_store::{NewEvent, Tx};

use crate::{
    commands::{save_harnesses::save_harnesses, save_isolation::save_isolation},
    machines_connection::Listener,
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
            ISOLATION => save_isolation(tx, machine, &event.content()?)?,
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
    tx.publish(NewEvent {
        topic: format!("machine:{machine}"),
        kind: "machine.event_skipped",
        actor: None,
        data: serde_json::json!({ "seq": event.seq, "kind": event.kind, "reason": reason }),
    })?;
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
    machines_store::link(tx.connection(), machine)?
        .filter(|link| link.connected && link.connection == connection)
        .map(|link| link.last_event)
        .ok_or_else(|| Error::conflict(CONNECTION_ENDED, "Another connection took over."))
}

pub(crate) const CONNECTION_ENDED: &str = "connection_ended";

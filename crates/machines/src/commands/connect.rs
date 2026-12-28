use huxflux_kernel::{Error, MachineId, Result};
use huxflux_protocol::Hello;
use huxflux_store::{NewEvent, Tx};

use crate::{
    machines_connection::Listener,
    machines_model::{Connected, check_protocol, resume},
    machines_store::{self, Link},
};

pub(crate) struct Opened {
    pub(crate) connection: u64,
    pub(crate) last_event: u64,
}

/// The newest connection wins, because the older one may be dead without the hub having noticed.
pub(crate) fn connect(
    tx: &mut Tx<'_>,
    listener: &dyn Listener,
    machine: MachineId,
    hello: Hello,
) -> Result<Opened> {
    check_protocol(&hello)?;
    let link = machines_store::link(tx.connection(), machine)?
        .ok_or_else(|| Error::not_found("machine_not_found", "This machine was removed from the hub."))?;
    let resume = resume(link.spool, link.last_event, &hello);
    let connection = link.connection + 1;
    let now = tx.now();
    let link = Link { connected: true, connection, spool: Some(hello.spool), last_event: resume.last_event };
    machines_store::save_connected(tx.connection(), machine, &link, &hello.version, now)?;
    tx.publish(NewEvent {
        topic: format!("machine:{machine}"),
        kind: "machine.connected",
        actor: None,
        data: serde_json::json!({ "connection": connection, "events_lost": resume.events_lost }),
    })?;
    listener
        .connected(tx, &Connected { machine, running: hello.running, events_lost: resume.events_lost })?;
    Ok(Opened { connection, last_event: resume.last_event })
}

use huxflux_kernel::{Error, MachineId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{machines_model::check_user, machines_store};

/// Ends its connection and its token. What runs on the machine is not stopped.
pub fn remove_machine(tx: &mut Tx<'_>, caller: Caller, id: MachineId) -> Result<()> {
    check_user(caller)?;
    if !machines_store::remove_machine(tx.connection(), id)? {
        return Err(Error::not_found("machine_not_found", "There is no such machine."));
    }
    tx.publish(NewEvent {
        topic: format!("machine:{id}"),
        kind: "machine.removed",
        actor: Some("user".into()),
        data: serde_json::json!({}),
    })
}

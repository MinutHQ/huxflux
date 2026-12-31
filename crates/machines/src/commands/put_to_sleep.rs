use huxflux_kernel::{MachineId, Result};
use huxflux_store::{NewEvent, Tx};

use crate::machines_store;

/// From now on, commands for it wait until a runner has come with a new token. So none reaches the runner that is about
/// to be stopped, however long it is still connected.
pub fn put_to_sleep(tx: &mut Tx<'_>, id: MachineId) -> Result<()> {
    if !machines_store::save_asleep(tx.connection(), id)? {
        return Ok(());
    }
    tx.publish(NewEvent {
        topic: format!("machine:{id}"),
        kind: "machine.asleep",
        actor: None,
        data: serde_json::json!({}),
    })
}

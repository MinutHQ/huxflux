use huxflux_kernel::Result;
use huxflux_protocol::{SET_HARNESSES, SetHarnesses};
use huxflux_store::Tx;

use crate::{commands::send_command::send_command, machines_store};

/// Tells every machine about these coding agents, in addition to its own. Does nothing for one that knows.
pub fn offer_harnesses(tx: &mut Tx<'_>, harnesses: Vec<serde_json::Value>) -> Result<()> {
    let text = serde_json::to_string(&harnesses)?;
    let data = serde_json::to_value(SetHarnesses { harnesses })?;
    for machine in machines_store::machines(tx.connection())? {
        if machines_store::save_offered(tx.connection(), machine.id, &text)? {
            send_command(tx, machine.id, SET_HARNESSES, data.clone())?;
        }
    }
    Ok(())
}

use huxflux_access::{Device, hash_token, new_token, use_pairing_code};
use huxflux_kernel::{MachineId, Result, check_name};
use huxflux_store::{NewEvent, Tx};

use crate::{commands::add_machine::renew_token, machines_store};

/// Returns the machine's token. With a code from `create_machine_code`, it is that machine and keeps its name. Only its hash is saved, so it can't be shown again.
pub fn pair_machine(tx: &mut Tx<'_>, code: &str, name: &str) -> Result<(MachineId, String)> {
    let now = tx.now().as_millisecond();
    if let Some(id) = machines_store::use_own_code(tx.connection(), &hash_token(code), now)? {
        return Ok((id, renew_token(tx, id)?.reveal().to_owned()));
    }
    let name = check_name(name)?;
    use_pairing_code(tx, code, Device::Machine)?;
    let (id, token) = (MachineId::generate(), new_token(Device::Machine)?);
    machines_store::add_machine(tx.connection(), id, name, &hash_token(&token), tx.now())?;
    tx.publish(NewEvent {
        topic: format!("machine:{id}"),
        kind: "machine.paired",
        actor: None,
        data: serde_json::json!({ "name": name }),
    })?;
    Ok((id, token))
}

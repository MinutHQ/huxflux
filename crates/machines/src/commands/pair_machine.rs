use huxflux_kernel::{Error, MachineId, Result};
use huxflux_store::{NewEvent, Tx};

use crate::{machines_model::check_name, machines_secrets, machines_store};

/// Returns the machine's token. Only its hash is saved, so it can't be shown again.
pub fn pair_machine(tx: &mut Tx<'_>, code: &str, name: &str) -> Result<(MachineId, String)> {
    let name = check_name(name)?;
    let now = tx.now();
    if !machines_store::use_code(tx.connection(), &machines_secrets::hash_code(code), now)? {
        return Err(Error::denied("invalid_code", "The code is wrong, used or expired. Create a new one."));
    }
    let (id, token) = (MachineId::generate(), machines_secrets::new_token()?);
    machines_store::add_machine(tx.connection(), id, name, &machines_secrets::hash_token(&token), now)?;
    tx.publish(NewEvent {
        topic: format!("machine:{id}"),
        kind: "machine.paired",
        actor: None,
        data: serde_json::json!({ "name": name }),
    })?;
    Ok((id, token))
}

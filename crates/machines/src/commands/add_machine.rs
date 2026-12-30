use huxflux_access::{Device, new_token};
use huxflux_kernel::{Error, MachineId, Result, Token, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::machines_store;

/// A machine that the hub makes itself, so that nobody has to type a code there. It can't connect before it has a
/// token from `renew_token`.
pub fn add_machine(tx: &mut Tx<'_>, caller: Caller, name: &str) -> Result<MachineId> {
    caller.require_user()?;
    let (id, name) = (MachineId::generate(), check_name(name)?);
    let unknown = Token::from(new_token(Device::Machine)?);
    machines_store::add_machine(tx.connection(), id, name, &unknown.hash(), tx.now())?;
    tx.publish(NewEvent {
        topic: format!("machine:{id}"),
        kind: "machine.paired",
        actor: Some(caller.name()),
        data: serde_json::json!({ "name": name }),
    })?;
    Ok(id)
}

/// The old one stops working. Only the new one's hash is saved.
pub fn renew_token(tx: &Tx<'_>, id: MachineId) -> Result<Token> {
    let token = Token::from(new_token(Device::Machine)?);
    if machines_store::save_token(tx.connection(), id, &token.hash())? {
        return Ok(token);
    }
    Err(Error::not_found("machine_not_found", "There is no such machine."))
}

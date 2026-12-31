use huxflux_access::{Device, new_token};
use huxflux_kernel::{Error, MachineId, Result, Token, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::machines_store;

/// A new machine elsewhere first has to download what it starts from.
const CODE_LIFETIME_MS: i64 = 30 * 60 * 1000;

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

/// For a machine elsewhere, whose maker could keep what it is given. The runner there exchanges this for a token, once.
/// What it had before stops working.
pub fn create_machine_code(tx: &Tx<'_>, id: MachineId) -> Result<Token> {
    // Long, because nobody types it.
    let code = Token::from(new_token(Device::Machine)?);
    renew_token(tx, id)?;
    let until = tx.now().as_millisecond() + CODE_LIFETIME_MS;
    machines_store::save_own_code(tx.connection(), id, &code.hash(), until)?;
    Ok(code)
}

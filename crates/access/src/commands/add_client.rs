use huxflux_kernel::{ClientId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_events::AccessEvent,
    access_model::{Client, Device},
    access_secrets::{hash_token, new_token},
    access_store,
};

/// Returns the client's token. Only its hash is saved, so it can't be shown again.
pub fn add_client(tx: &mut Tx<'_>, caller: Caller, name: &str) -> Result<(ClientId, String)> {
    caller.require_user()?;
    save(tx, name)
}

pub(crate) fn save(tx: &mut Tx<'_>, name: &str) -> Result<(ClientId, String)> {
    let created_at_ms = tx.now().as_millisecond();
    let client = Client { id: ClientId::generate(), name: check_name(name)?.to_owned(), created_at_ms };
    let token = new_token(Device::Client)?;
    access_store::add_client(tx.connection(), &client, &hash_token(&token))?;
    tx.publish(NewEvent::new(
        format!("client:{}", client.id),
        None,
        &AccessEvent::ClientAdded(client.clone()),
    )?)?;
    Ok((client.id, token))
}

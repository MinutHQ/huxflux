use huxflux_kernel::{Result, ServerId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::turn_tools;

use crate::{
    exchange_credentials::Credentials, exchange_model::Server, exchange_store as store,
    exchange_tools::PUSH_ARTIFACT,
};

/// The token is checked already. The same person on the same server again only gets the new token.
pub(crate) fn save_server(
    tx: &mut Tx<'_>,
    caller: Caller,
    new: Server,
    credentials: &Credentials,
) -> Result<ServerId> {
    caller.require_user()?;
    let id = store::save_server(tx.connection(), &new, credentials)?;
    // Until now, no agent has heard that there are other servers.
    turn_tools(tx, &[PUSH_ARTIFACT], true)?;
    tx.publish(NewEvent {
        topic: format!("artifact-server:{id}"),
        kind: "artifact_server.connected",
        actor: Some(caller.name()),
        data: serde_json::to_value(&Server { id, ..new })?,
    })?;
    Ok(id)
}

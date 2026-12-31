use huxflux_artifacts::drop_copy;
use huxflux_kernel::{Result, ServerId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::turn_tools;
use serde_json::json;

use crate::{exchange_model::server_not_found, exchange_store as store, exchange_tools::PUSH_ARTIFACT};

/// Deletes the token, and everything that came from there. What was made here stays.
pub(crate) fn disconnect_server(tx: &mut Tx<'_>, caller: Caller, id: ServerId) -> Result<()> {
    caller.require_user()?;
    store::server(tx.connection(), id)?.ok_or_else(server_not_found)?;
    for link in store::links(tx.connection(), id)? {
        match drop_copy(tx, link.artifact) {
            Err(error) if error.code() == "artifact_not_found" => {}
            dropped => drop(dropped?),
        }
    }
    store::remove_server(tx.connection(), id)?;
    if store::servers(tx.connection())?.is_empty() {
        turn_tools(tx, &[PUSH_ARTIFACT], false)?;
    }
    tx.publish(NewEvent {
        topic: format!("artifact-server:{id}"),
        kind: "artifact_server.disconnected",
        actor: Some(caller.name()),
        data: json!({ "id": id }),
    })
}

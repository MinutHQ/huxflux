use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, Result};
use huxflux_store::Tx;

use crate::{
    connections_events::Interest,
    connections_webhooks_model::{address, webhook_id},
    connections_webhooks_store,
};

/// Nothing more is sent, also not what was on its way.
pub fn unsubscribe(
    tx: &mut Tx<'_>,
    me: ConnectionId,
    name: &str,
    request: Option<OutsideRequestId>,
    url: &str,
) -> Result<()> {
    let interest = Interest { connection: me, name: name.into(), request };
    let id = webhook_id(&interest, &address(url)?);
    if connections_webhooks_store::remove(tx.connection(), &id)? {
        return Ok(());
    }
    Err(Error::not_found("subscription_not_found", "There is no such subscription."))
}

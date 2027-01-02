use huxflux_kernel::{ConnectionId, Result, hash_secret};
use huxflux_store::{NewEvent, Tx};

use crate::{access_connect_store as store, access_events::AccessEvent};

/// A system signs out with either of its tokens, and then none of them works. The connection stays for the user, with
/// its work.
pub fn revoke_tokens(tx: &mut Tx<'_>, token: &str, client: &str) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    let found = match token.split_once('.') {
        Some((family, _)) => {
            store::sign_in(tx.connection(), &hash_secret(family))?.map(|one| (one.connection, one.client))
        }
        None => {
            store::of_token(tx.connection(), &hash_secret(token), now_ms)?.map(|(id, owner, _)| (id, owner))
        }
    };
    match found.filter(|(_, owner)| owner == client) {
        Some((connection, _)) => sign_out(tx, connection),
        None => Ok(()),
    }
}

/// Ends all of its tokens, and what it has open.
pub(crate) fn sign_out(tx: &mut Tx<'_>, id: ConnectionId) -> Result<()> {
    store::sign_out(tx.connection(), id)?;
    tx.publish(NewEvent::new(format!("connection:{id}"), None, &AccessEvent::ConnectionSignedOut {})?)
}

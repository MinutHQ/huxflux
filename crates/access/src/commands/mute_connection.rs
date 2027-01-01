use huxflux_kernel::{AgentId, ConnectionId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{access_mutes_store, commands::change_connection::announce_change};

/// It can't write in this chat any more, or anywhere without one. Work that it started goes on.
pub fn mute_connection(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ConnectionId,
    chat: Option<AgentId>,
    muted: bool,
) -> Result<()> {
    caller.require_user()?;
    let save = if muted { access_mutes_store::mute } else { access_mutes_store::unmute };
    save(tx.connection(), id, chat)?;
    announce_change(tx, caller, id)
}

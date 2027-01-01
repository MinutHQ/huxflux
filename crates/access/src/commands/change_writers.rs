use huxflux_kernel::{ConnectionId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    access_bots_model::Writers, access_bots_queries::is_linked, access_bots_store,
    commands::change_connection::announce_change,
};

/// Whose words this bot may bring. Each message reads it again, so it counts from now on.
pub fn change_writers(tx: &mut Tx<'_>, caller: Caller, id: ConnectionId, writers: Writers) -> Result<()> {
    caller.require_user()?;
    let writers = writers.checked()?;
    if !is_linked(tx.connection(), id)? {
        let text = "Only a bot of a linked system says who writes through it.";
        return Err(Error::conflict("not_linked", text));
    }
    access_bots_store::save_writers(tx.connection(), id, &writers)?;
    announce_change(tx, caller, id)
}

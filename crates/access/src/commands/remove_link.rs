use huxflux_kernel::{LinkId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_bots_queries::link, access_bots_store, access_events::AccessEvent,
    commands::remove_connection::take_back,
};

pub const LINK_REMOVED: &str = "link.removed";

/// The keys of all its bots stop working at once. `caller` is missing if the other system ended it.
pub fn remove_link(tx: &mut Tx<'_>, caller: Option<Caller>, id: LinkId) -> Result<()> {
    caller.map_or(Ok(()), Caller::require_user)?;
    link(tx.connection(), id)?;
    for (bot, _) in access_bots_store::bots_of(tx.connection(), id)? {
        take_back(tx, caller.unwrap_or(Caller::Outside(bot)), bot)?;
    }
    access_bots_store::remove_link(tx.connection(), id)?;
    let by = caller.map(Caller::name);
    tx.publish(NewEvent::new(format!("link:{id}"), by, &AccessEvent::LinkRemoved {})?)
}

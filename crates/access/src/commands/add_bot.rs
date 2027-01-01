use huxflux_kernel::{ConnectionId, Error, LinkId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    access_bots_model::NewBot,
    access_bots_queries::link,
    access_bots_store,
    access_connections_model::Rights,
    commands::add_connection::{add, announce},
};

/// Lets a bot of a linked system work here. Returns its key, which can't be shown again.
pub fn add_bot(
    tx: &mut Tx<'_>,
    caller: Caller,
    to: LinkId,
    bot: NewBot,
    rights: Rights,
) -> Result<(ConnectionId, String)> {
    caller.require_user()?;
    let (link, bot) = (link(tx.connection(), to)?, bot.checked()?);
    if access_bots_store::bots_of(tx.connection(), to)?.iter().any(|(_, code)| *code == bot.code) {
        return Err(Error::conflict("bot_exists", "This bot works here already."));
    }
    let (id, key) = add(tx, caller, &bot.name, rights)?;
    access_bots_store::add_bot(tx.connection(), id, &link, &bot)?;
    announce(tx, caller, id)?;
    Ok((id, key))
}

use std::collections::BTreeSet;

use huxflux_kernel::{ConnectionId, LinkId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{access_bots_store, commands::remove_connection::take_back};

/// Takes back the keys of bots that their system no longer lists, because only it can vouch for them. Returns those.
pub fn drop_unlisted(tx: &mut Tx<'_>, link: LinkId, listed: &BTreeSet<String>) -> Result<Vec<ConnectionId>> {
    let mut dropped = Vec::new();
    for (bot, code) in access_bots_store::bots_of(tx.connection(), link)? {
        if !listed.contains(&code) {
            take_back(tx, Caller::Outside(bot), bot)?;
            dropped.push(bot);
        }
    }
    Ok(dropped)
}

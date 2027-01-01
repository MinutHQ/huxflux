use huxflux_access::{bots_of, link, links};
use huxflux_kernel::{ConnectionId, LinkId, Result};
use rusqlite::Connection;

use crate::{
    links_model::{LinkState, Linked, System},
    links_protocol::{Admitted, News},
    links_store,
};

pub(crate) fn system_of(connection: &Connection, id: LinkId) -> Result<System> {
    // Gone in both places at once, so `access` says what is missing.
    link(connection, id)?;
    links_store::system(connection, id)?
        .ok_or_else(|| huxflux_kernel::Error::not_found("link_not_found", "There is no such link."))
}

/// The link of a bot that may still work here.
pub fn link_of(connection: &Connection, bot: ConnectionId) -> Result<Option<LinkId>> {
    Ok(links_store::way(connection, bot)?.map(|(link, _)| link))
}

/// What its system has to know now. `address` is where this hub can be reached.
pub(crate) fn news(connection: &Connection, link: LinkId, address: Option<&str>) -> Result<News> {
    let mut agents = Vec::new();
    for (bot, id) in bots_of(connection, link)? {
        agents.push(Admitted { id, key: links_store::new_key(connection, bot)? });
    }
    Ok(News { address: address.map(|address| format!("{address}/a2a")), agents })
}

/// Whether it knows that already.
pub(crate) fn is_told(system: &System, news: &News) -> bool {
    !news.has_keys() && system.told.as_deref() == Some(&news.mark())
}

pub(crate) fn linked(connection: &Connection, address: Option<&str>) -> Result<Vec<Linked>> {
    let mut all = Vec::new();
    for link in links(connection)? {
        let Some(system) = links_store::system(connection, link.id)? else { continue };
        let bots = bots_of(connection, link.id)?.into_iter().map(|(bot, _)| bot).collect();
        let state = if !is_told(&system, &news(connection, link.id, address)?) {
            LinkState::Connecting
        } else if address.is_some() {
            LinkState::Connected
        } else {
            LinkState::OneWay
        };
        all.push(Linked { link, url: system.url, bots, state });
    }
    Ok(all)
}

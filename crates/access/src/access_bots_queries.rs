use huxflux_kernel::{AgentId, ConnectionId, Error, ErrorKind, LinkId, Result, harmless_name};
use huxflux_protocol::BotAuthor;
use rusqlite::Connection;

use crate::{
    access_bots_model::{Link, Person},
    access_bots_store,
    access_connections_queries::connection_name,
};

/// How a message shows an outside agent, also one that was removed.
pub fn bot_author(connection: &Connection, id: ConnectionId) -> Result<BotAuthor> {
    let name = harmless_name(&connection_name(connection, id)?);
    let bot = access_bots_store::bot(connection, id)?;
    let (system, picture) = bot.map(|bot| (bot.system, bot.picture)).unzip();
    Ok(BotAuthor { id, name, system, picture: picture.flatten() })
}

/// The guest who writes through this bot, or `None` if it acts for the user. Read it in the transaction that takes the
/// message. Without a link, nothing that it says about people is believed.
pub fn writer(connection: &Connection, id: ConnectionId, from: Option<Person>) -> Result<Option<Person>> {
    let Some(bot) = access_bots_store::bot(connection, id)? else { return Ok(None) };
    let link = access_bots_store::link(connection, bot.link)?.ok_or_else(link_not_found)?;
    bot.writers.check(&link.person, from)
}

/// Whether it came with a link, so that it has to say who writes.
pub fn is_linked(connection: &Connection, id: ConnectionId) -> Result<bool> {
    Ok(access_bots_store::bot(connection, id)?.is_some())
}

/// Without `agent`, whether it is muted everywhere.
pub fn is_muted(connection: &Connection, id: ConnectionId, agent: Option<AgentId>) -> Result<bool> {
    Ok(access_bots_store::mutes(connection, id)?.iter().any(|muted| muted.is_none() || *muted == agent))
}

/// An error if it may not write here.
pub fn check_not_muted(connection: &Connection, id: ConnectionId, agent: Option<AgentId>) -> Result<()> {
    if is_muted(connection, id, agent)? {
        return Err(Error::denied("muted", "The user of this hub has muted you. Your work goes on."));
    }
    Ok(())
}

pub fn links(connection: &Connection) -> Result<Vec<Link>> {
    access_bots_store::links(connection)
}

pub fn link(connection: &Connection, id: LinkId) -> Result<Link> {
    access_bots_store::link(connection, id)?.ok_or_else(link_not_found)
}

/// The bots of a link that still have a key, with their IDs in the other system.
pub fn bots_of(connection: &Connection, link: LinkId) -> Result<Vec<(ConnectionId, String)>> {
    access_bots_store::bots_of(connection, link)
}

pub(crate) fn link_not_found() -> Error {
    Error::new(ErrorKind::NotFound, "link_not_found", "There is no such link.")
}

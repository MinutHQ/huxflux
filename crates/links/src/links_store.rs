use huxflux_kernel::{AgentId, ConnectionId, EntryId, LinkId, Result};
use huxflux_outbound::Credentials;
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use url::Url;

use crate::links_model::{Call, System};

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn system_row(row: &Row<'_>) -> rusqlite::Result<System> {
    Ok(System {
        link: row.get::<_, String>("link")?.parse().map_err(broken)?,
        url: row.get("url")?,
        api: row.get("api")?,
        told: row.get("told")?,
        tries: row.get("tries")?,
        next_at_ms: row.get("next_at_ms")?,
        read_at_ms: row.get("read_at_ms")?,
    })
}

const SYSTEMS: &str = "SELECT link, url, api, told, tries, next_at_ms, read_at_ms FROM links_systems";

pub(crate) fn systems(connection: &Connection) -> Result<Vec<System>> {
    let mut query = connection.prepare_cached(&format!("{SYSTEMS} ORDER BY link"))?;
    Ok(query.query_map([], system_row)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn system(connection: &Connection, link: LinkId) -> Result<Option<System>> {
    let sql = format!("{SYSTEMS} WHERE link = ?1");
    Ok(connection.query_row(&sql, [link.to_string()], system_row).optional()?)
}

pub(crate) fn is_linked_to(connection: &Connection, url: &Url) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM links_systems WHERE url = ?1)";
    Ok(connection.query_row(sql, [url.as_str()], |row| row.get(0))?)
}

pub(crate) fn add_system(
    connection: &Connection,
    link: LinkId,
    (url, api): (&Url, &Url),
    token: &Credentials,
    now_ms: i64,
) -> Result<()> {
    let sql = "INSERT INTO links_systems (link, url, api, token, read_at_ms)
               VALUES (?1, ?2, ?3, seal(?4, 'linked-system'), ?5)";
    let token = serde_json::to_string(token)?;
    connection.execute(sql, params![link.to_string(), url.as_str(), api.as_str(), token, now_ms])?;
    Ok(())
}

pub(crate) fn remove_system(connection: &Connection, link: LinkId) -> Result<()> {
    connection.execute("DELETE FROM links_systems WHERE link = ?1", [link.to_string()])?;
    Ok(())
}

/// Only for requests to exactly this system.
pub(crate) fn credentials(connection: &Connection, link: LinkId) -> Result<Option<Credentials>> {
    let sql = "SELECT unseal(token, 'linked-system') FROM links_systems WHERE link = ?1";
    let token: Option<Option<String>> =
        connection.query_row(sql, [link.to_string()], |row| row.get(0)).optional()?;
    Ok(token.flatten().map(|token| serde_json::from_str(&token)).transpose()?)
}

pub(crate) fn save_credentials(connection: &Connection, link: LinkId, new: &Credentials) -> Result<()> {
    let sql = "UPDATE links_systems SET token = seal(?2, 'linked-system') WHERE link = ?1";
    connection.execute(sql, [link.to_string(), serde_json::to_string(new)?])?;
    Ok(())
}

pub(crate) fn save_told(connection: &Connection, link: LinkId, told: &str) -> Result<()> {
    let sql = "UPDATE links_systems SET told = ?2, tries = 0, next_at_ms = 0 WHERE link = ?1";
    connection.execute(sql, [&link.to_string(), told])?;
    Ok(())
}

pub(crate) fn try_again(connection: &Connection, link: LinkId, next_at_ms: i64) -> Result<()> {
    let sql = "UPDATE links_systems SET tries = tries + 1, next_at_ms = ?2 WHERE link = ?1";
    connection.execute(sql, params![link.to_string(), next_at_ms])?;
    Ok(())
}

pub(crate) fn save_read(connection: &Connection, link: LinkId, now_ms: i64) -> Result<()> {
    let sql = "UPDATE links_systems SET read_at_ms = ?2 WHERE link = ?1";
    connection.execute(sql, params![link.to_string(), now_ms])?;
    Ok(())
}

pub(crate) fn add_bot(
    connection: &Connection,
    bot: ConnectionId,
    link: LinkId,
    url: &Url,
    key: &str,
) -> Result<()> {
    let sql = "INSERT INTO links_bots (bot, link, url, key) VALUES (?1, ?2, ?3, seal(?4, 'bot-key'))";
    connection.execute(sql, [&bot.to_string(), &link.to_string(), url.as_str(), key])?;
    Ok(())
}

pub(crate) fn save_address(connection: &Connection, bot: ConnectionId, url: &Url) -> Result<()> {
    connection.execute("UPDATE links_bots SET url = ?2 WHERE bot = ?1", [&bot.to_string(), url.as_str()])?;
    Ok(())
}

/// A key that its system doesn't have yet.
pub(crate) fn new_key(connection: &Connection, bot: ConnectionId) -> Result<Option<String>> {
    let sql = "SELECT unseal(key, 'bot-key') FROM links_bots WHERE bot = ?1";
    let key: Option<Option<String>> =
        connection.query_row(sql, [bot.to_string()], |row| row.get(0)).optional()?;
    Ok(key.flatten())
}

pub(crate) fn forget_key(connection: &Connection, bot: ConnectionId) -> Result<()> {
    connection.execute("UPDATE links_bots SET key = NULL WHERE bot = ?1", [bot.to_string()])?;
    Ok(())
}

/// Where a bot is, and its link.
pub(crate) fn way(connection: &Connection, bot: ConnectionId) -> Result<Option<(LinkId, String)>> {
    let read = |row: &Row<'_>| Ok((row.get::<_, String>(0)?.parse().map_err(broken)?, row.get(1)?));
    let sql = "SELECT link, url FROM links_bots WHERE bot = ?1";
    Ok(connection.query_row(sql, [bot.to_string()], read).optional()?)
}

/// The context and the open task of a chat there.
pub(crate) fn talk(
    connection: &Connection,
    bot: ConnectionId,
    agent: AgentId,
) -> Result<(Option<String>, Option<String>)> {
    let sql = "SELECT context, task FROM links_talks WHERE bot = ?1 AND agent = ?2";
    let ids = [bot.to_string(), agent.to_string()];
    let found = connection.query_row(sql, ids, |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
    Ok(found.unwrap_or_default())
}

pub(crate) fn save_talk(
    connection: &Connection,
    bot: ConnectionId,
    agent: AgentId,
    (context, task): (Option<&str>, Option<&str>),
) -> Result<()> {
    let sql = "INSERT INTO links_talks (bot, agent, context, task) VALUES (?1, ?2, ?3, ?4)
               ON CONFLICT DO UPDATE SET context = excluded.context, task = excluded.task";
    connection.execute(sql, params![bot.to_string(), agent.to_string(), context, task])?;
    Ok(())
}

pub(crate) fn call(connection: &Connection, entry: EntryId, bot: ConnectionId) -> Result<Option<Call>> {
    let read = |row: &Row<'_>| {
        Ok(Call {
            task: row.get("task")?,
            tries: row.get("tries")?,
            next_at_ms: row.get("next_at_ms")?,
            began_at_ms: row.get("began_at_ms")?,
        })
    };
    let sql = "SELECT * FROM links_calls WHERE entry = ?1 AND bot = ?2";
    Ok(connection.query_row(sql, [entry.to_string(), bot.to_string()], read).optional()?)
}

pub(crate) fn save_call(
    connection: &Connection,
    entry: EntryId,
    bot: ConnectionId,
    call: &Call,
) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO links_calls (entry, bot, task, tries, next_at_ms, began_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    let Call { task, tries, next_at_ms, began_at_ms } = call;
    connection
        .execute(sql, params![entry.to_string(), bot.to_string(), task, tries, next_at_ms, began_at_ms])?;
    Ok(())
}

pub(crate) fn end_call(connection: &Connection, entry: EntryId, bot: ConnectionId) -> Result<()> {
    let sql = "DELETE FROM links_calls WHERE entry = ?1 AND bot = ?2";
    connection.execute(sql, [entry.to_string(), bot.to_string()])?;
    Ok(())
}

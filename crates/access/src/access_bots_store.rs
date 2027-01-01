use huxflux_kernel::{AgentId, ConnectionId, LinkId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    access_bots_model::{Bot, Link, NewBot, Person, Writers},
    access_connections_store::broken,
};

pub(crate) fn add_link(connection: &Connection, link: &Link) -> Result<()> {
    let sql = "INSERT INTO access_links (id, system, person, person_name, created_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5)";
    let Link { id, system, person, created_at_ms } = link;
    connection.execute(sql, params![id.to_string(), system, person.id, person.name, created_at_ms])?;
    Ok(())
}

fn link_row(row: &Row<'_>) -> rusqlite::Result<Link> {
    Ok(Link {
        id: row.get::<_, String>("id")?.parse().map_err(broken)?,
        system: row.get("system")?,
        person: Person { id: row.get("person")?, name: row.get("person_name")? },
        created_at_ms: row.get("created_at_ms")?,
    })
}

pub(crate) fn link(connection: &Connection, id: LinkId) -> Result<Option<Link>> {
    let sql = "SELECT * FROM access_links WHERE id = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], link_row).optional()?)
}

pub(crate) fn links(connection: &Connection) -> Result<Vec<Link>> {
    let sql = "SELECT * FROM access_links ORDER BY id";
    Ok(connection.prepare_cached(sql)?.query_map([], link_row)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn remove_link(connection: &Connection, id: LinkId) -> Result<()> {
    connection.execute("DELETE FROM access_links WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub(crate) fn add_bot(connection: &Connection, id: ConnectionId, link: &Link, bot: &NewBot) -> Result<()> {
    let sql = "INSERT INTO access_bots (connection, link, system, code, description, picture, writers)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
    connection.execute(
        sql,
        params![
            id.to_string(),
            link.id.to_string(),
            link.system,
            bot.code,
            bot.description,
            bot.picture.map(|hash| hash.to_string()),
            serde_json::to_string(&bot.writers)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn save_writers(connection: &Connection, id: ConnectionId, writers: &Writers) -> Result<()> {
    let sql = "UPDATE access_bots SET writers = ?2 WHERE connection = ?1";
    connection.execute(sql, params![id.to_string(), serde_json::to_string(writers)?])?;
    Ok(())
}

pub(crate) fn bot(connection: &Connection, id: ConnectionId) -> Result<Option<Bot>> {
    let sql = "SELECT * FROM access_bots WHERE connection = ?1";
    let row = |row: &Row<'_>| {
        let picture: Option<String> = row.get("picture")?;
        Ok(Bot {
            link: row.get::<_, String>("link")?.parse().map_err(broken)?,
            system: row.get("system")?,
            description: row.get("description")?,
            picture: picture.map(|hash| hash.parse()).transpose().map_err(broken)?,
            writers: serde_json::from_str(&row.get::<_, String>("writers")?).map_err(broken)?,
        })
    };
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], row).optional()?)
}

/// Those of a link that still have a key, with their IDs in the other system.
pub(crate) fn bots_of(connection: &Connection, link: LinkId) -> Result<Vec<(ConnectionId, String)>> {
    let sql =
        "SELECT b.connection, b.code FROM access_bots b JOIN access_connections c ON c.id = b.connection
               WHERE b.link = ?1 AND c.token_hash IS NOT NULL ORDER BY b.connection";
    let row = |row: &Row<'_>| Ok((row.get::<_, String>(0)?.parse().map_err(broken)?, row.get(1)?));
    Ok(connection
        .prepare_cached(sql)?
        .query_map([link.to_string()], row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn mute(connection: &Connection, id: ConnectionId, agent: Option<AgentId>) -> Result<()> {
    let sql = "INSERT INTO access_mutes (connection, agent) VALUES (?1, ?2) ON CONFLICT DO NOTHING";
    connection.execute(sql, [id.to_string(), place(agent)])?;
    Ok(())
}

pub(crate) fn unmute(connection: &Connection, id: ConnectionId, agent: Option<AgentId>) -> Result<()> {
    let sql = "DELETE FROM access_mutes WHERE connection = ?1 AND agent = ?2";
    connection.execute(sql, [id.to_string(), place(agent)])?;
    Ok(())
}

fn place(agent: Option<AgentId>) -> String {
    agent.map(|agent| agent.to_string()).unwrap_or_default()
}

/// The chats where it is muted. `None` is for all.
pub(crate) fn mutes(connection: &Connection, id: ConnectionId) -> Result<Vec<Option<AgentId>>> {
    let sql = "SELECT agent FROM access_mutes WHERE connection = ?1 ORDER BY agent";
    let row = |row: &Row<'_>| {
        let agent: String = row.get(0)?;
        if agent.is_empty() { Ok(None) } else { agent.parse().map(Some).map_err(broken) }
    };
    Ok(connection.prepare_cached(sql)?.query_map([id.to_string()], row)?.collect::<rusqlite::Result<_>>()?)
}

use huxflux_kernel::{ConnectionId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::{access_connections_model::OutsideAgent, access_mutes_store};

pub(crate) fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

/// Without where it is muted, which `complete` adds.
fn outside_agent(row: &Row<'_>) -> rusqlite::Result<OutsideAgent> {
    Ok(OutsideAgent {
        id: row.get::<_, String>("id")?.parse().map_err(broken)?,
        name: row.get("name")?,
        picture: row
            .get::<_, Option<String>>("picture")?
            .map(|hash| hash.parse())
            .transpose()
            .map_err(broken)?,
        muted: false,
        muted_in: Vec::new(),
        rights: serde_json::from_str(&row.get::<_, String>("rights")?).map_err(broken)?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

fn complete(connection: &Connection, one: OutsideAgent) -> Result<OutsideAgent> {
    let (everywhere, chats): (Vec<_>, Vec<_>) =
        access_mutes_store::mutes(connection, one.id)?.into_iter().partition(Option::is_none);
    let (muted, muted_in) = (!everywhere.is_empty(), chats.into_iter().flatten().collect());
    Ok(OutsideAgent { muted, muted_in, ..one })
}

pub(crate) fn connections(connection: &Connection) -> Result<Vec<OutsideAgent>> {
    let sql = "SELECT * FROM access_connections WHERE token_hash IS NOT NULL ORDER BY id";
    let found: Vec<_> =
        connection.prepare_cached(sql)?.query_map([], outside_agent)?.collect::<rusqlite::Result<_>>()?;
    found.into_iter().map(|one| complete(connection, one)).collect()
}

pub(crate) fn with_token(connection: &Connection, token_hash: &str) -> Result<Option<OutsideAgent>> {
    let sql = "SELECT * FROM access_connections WHERE token_hash = ?1";
    let found = connection.prepare_cached(sql)?.query_row([token_hash], outside_agent).optional()?;
    found.map(|one| complete(connection, one)).transpose()
}

pub(crate) fn find(connection: &Connection, id: ConnectionId) -> Result<Option<OutsideAgent>> {
    let sql = "SELECT * FROM access_connections WHERE id = ?1 AND token_hash IS NOT NULL";
    let found = connection.prepare_cached(sql)?.query_row([id.to_string()], outside_agent).optional()?;
    found.map(|one| complete(connection, one)).transpose()
}

/// Also of one that was removed.
pub(crate) fn even_removed(connection: &Connection, id: ConnectionId) -> Result<Option<OutsideAgent>> {
    let sql = "SELECT * FROM access_connections WHERE id = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], outside_agent).optional()?)
}

pub(crate) fn add(connection: &Connection, one: &OutsideAgent, token_hash: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO access_connections (id, name, token_hash, rights, created_at_ms, picture)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            one.id.to_string(),
            one.name,
            token_hash,
            serde_json::to_string(&one.rights)?,
            one.created_at_ms,
            one.picture.map(|hash| hash.to_string()),
        ],
    )?;
    Ok(())
}

pub(crate) fn save(connection: &Connection, one: &OutsideAgent) -> Result<()> {
    connection.execute(
        "UPDATE access_connections SET name = ?2, rights = ?3, picture = ?4 WHERE id = ?1",
        params![
            one.id.to_string(),
            one.name,
            serde_json::to_string(&one.rights)?,
            one.picture.map(|hash| hash.to_string()),
        ],
    )?;
    Ok(())
}

pub(crate) fn forget_token(connection: &Connection, id: ConnectionId) -> Result<()> {
    connection.execute("UPDATE access_connections SET token_hash = NULL WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

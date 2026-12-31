use huxflux_kernel::{CredentialId, Error, Result};
use huxflux_protocol::CredentialHeader;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    profiles_credentials::{Credential, CredentialContent, Used},
    profiles_given::GivenTo,
    profiles_store::broken,
};

fn read(row: &Row<'_>) -> rusqlite::Result<Credential> {
    let content = serde_json::from_str(&row.get::<_, String>("content")?).map_err(broken)?;
    let needs_secret = row.get("needs_secret")?;
    Ok(Credential { id: row.get::<_, String>("id")?.parse().map_err(broken)?, content, needs_secret })
}

pub(crate) fn not_found() -> Error {
    Error::not_found("credential_not_found", "There is no such credential.")
}

pub(crate) fn credentials(connection: &Connection) -> Result<Vec<Credential>> {
    let sql = "SELECT id, content, secret = '' AS needs_secret FROM profiles_credentials ORDER BY name";
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map([], read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn credential(connection: &Connection, id: CredentialId) -> Result<Credential> {
    let sql = "SELECT id, content, secret = '' AS needs_secret FROM profiles_credentials WHERE id = ?1";
    connection.prepare_cached(sql)?.query_row([id.to_string()], read).optional()?.ok_or_else(not_found)
}

/// Says whether it is new.
pub(crate) fn give(connection: &Connection, id: CredentialId, to: GivenTo) -> Result<bool> {
    let sql = "INSERT OR IGNORE INTO profiles_given (credential, given_to) VALUES (?1, ?2)";
    Ok(connection.execute(sql, [id.to_string(), to.to_string()])? > 0)
}

pub(crate) fn given(connection: &Connection, to: GivenTo) -> Result<Vec<CredentialId>> {
    let sql = "SELECT credential FROM profiles_given WHERE given_to = ?1 ORDER BY credential";
    let mut statement = connection.prepare_cached(sql)?;
    let rows =
        statement.query_map([to.to_string()], |row| row.get::<_, String>(0)?.parse().map_err(broken))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Says whether it was given to them.
pub(crate) fn take_back(connection: &Connection, id: CredentialId, from: GivenTo) -> Result<bool> {
    let sql = "DELETE FROM profiles_given WHERE credential = ?1 AND given_to = ?2";
    Ok(connection.execute(sql, [id.to_string(), from.to_string()])? > 0)
}

pub(crate) fn given_to(connection: &Connection, id: CredentialId) -> Result<Vec<String>> {
    let sql = "SELECT given_to FROM profiles_given WHERE credential = ?1 ORDER BY given_to";
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map([id.to_string()], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn note_turn(connection: &Connection, id: CredentialId, at_ms: i64) -> Result<()> {
    let sql = "UPDATE profiles_credentials SET last_turn_at_ms = ?2 WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), at_ms])?;
    Ok(())
}

pub(crate) fn last_turn(connection: &Connection, id: CredentialId) -> Result<Option<i64>> {
    let sql = "SELECT last_turn_at_ms FROM profiles_credentials WHERE id = ?1";
    Ok(connection.query_row(sql, [id.to_string()], |row| row.get(0))?)
}

/// `None` if its secret was lost. The agent then works without it.
pub(crate) fn used(connection: &Connection, id: CredentialId) -> Result<Option<Used>> {
    let sql =
        "SELECT id, content, version, secret = '' AS needs_secret FROM profiles_credentials WHERE id = ?1";
    let found = connection
        .prepare_cached(sql)?
        .query_row([id.to_string()], |row| Ok((read(row)?, row.get("version")?)))
        .optional()?;
    let (Credential { content, needs_secret, .. }, version) = found.ok_or_else(not_found)?;
    Ok((!needs_secret).then(|| content.used(id, version)))
}

pub(crate) fn header(connection: &Connection, id: CredentialId) -> Result<CredentialHeader> {
    let sql = "SELECT id, content, unseal(secret, id) AS secret, 0 AS needs_secret
               FROM profiles_credentials WHERE id = ?1 AND secret != ''";
    let found = connection
        .prepare_cached(sql)?
        .query_row([id.to_string()], |row| Ok((read(row)?, row.get::<_, String>("secret")?)))
        .optional()?;
    let (Credential { content, .. }, secret) = found.ok_or_else(not_found)?;
    Ok(content.header(&secret))
}

pub(crate) fn add(
    connection: &Connection,
    id: CredentialId,
    content: &CredentialContent,
    secret: &str,
) -> Result<()> {
    connection.execute(
        "INSERT INTO profiles_credentials (id, name, content, secret, version)
         VALUES (?1, ?2, ?3, seal(?4, ?1), 1)",
        params![id.to_string(), content.name, serde_json::to_string(content)?, secret],
    )?;
    Ok(())
}

/// Without `secret`, the old one stays.
pub(crate) fn change(
    connection: &Connection,
    id: CredentialId,
    content: &CredentialContent,
    secret: Option<&str>,
) -> Result<()> {
    let changed = connection.execute(
        "UPDATE profiles_credentials
         SET name = ?2, content = ?3, secret = coalesce(seal(?4, id), secret), version = version + 1
         WHERE id = ?1",
        params![id.to_string(), content.name, serde_json::to_string(content)?, secret],
    )?;
    if changed == 0 { Err(not_found()) } else { Ok(()) }
}

pub(crate) fn remove(connection: &Connection, id: CredentialId) -> Result<bool> {
    let removed = connection.execute("DELETE FROM profiles_credentials WHERE id = ?1", [id.to_string()])?;
    Ok(removed > 0)
}

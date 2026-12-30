use huxflux_kernel::{CredentialId, Error, Result};
use huxflux_protocol::{CredentialHeader, UsedCredential};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    profiles_credentials::{Credential, CredentialContent},
    profiles_store::broken,
};

fn read(row: &Row<'_>) -> rusqlite::Result<Credential> {
    let content = serde_json::from_str(&row.get::<_, String>("content")?).map_err(broken)?;
    Ok(Credential { id: row.get::<_, String>("id")?.parse().map_err(broken)?, content })
}

pub(crate) fn not_found() -> Error {
    Error::not_found("credential_not_found", "There is no such credential.")
}

pub(crate) fn credentials(connection: &Connection) -> Result<Vec<Credential>> {
    let sql = "SELECT id, content FROM profiles_credentials ORDER BY name";
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map([], read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn used(connection: &Connection, id: CredentialId) -> Result<UsedCredential> {
    let sql = "SELECT id, content, version FROM profiles_credentials WHERE id = ?1";
    let found = connection
        .prepare_cached(sql)?
        .query_row([id.to_string()], |row| Ok((read(row)?, row.get("version")?)))
        .optional()?;
    let (Credential { content, .. }, version) = found.ok_or_else(not_found)?;
    Ok(content.used(id, version))
}

pub(crate) fn header(connection: &Connection, id: CredentialId) -> Result<CredentialHeader> {
    let sql = "SELECT id, content, secret FROM profiles_credentials WHERE id = ?1";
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
        "INSERT INTO profiles_credentials (id, name, content, secret, version) VALUES (?1, ?2, ?3, ?4, 1)",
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
         SET name = ?2, content = ?3, secret = coalesce(?4, secret), version = version + 1 WHERE id = ?1",
        params![id.to_string(), content.name, serde_json::to_string(content)?, secret],
    )?;
    if changed == 0 { Err(not_found()) } else { Ok(()) }
}

pub(crate) fn remove(connection: &Connection, id: CredentialId) -> Result<bool> {
    let removed = connection.execute("DELETE FROM profiles_credentials WHERE id = ?1", [id.to_string()])?;
    Ok(removed > 0)
}

use huxflux_kernel::{ClientId, Error, Result};
use huxflux_tunnel::PublicKey;
use rusqlite::{Connection, OptionalExtension, params};

use crate::remote_model::{Relay, check_url};

pub(crate) fn relay(connection: &Connection) -> Result<Option<Relay>> {
    let sql = "SELECT url, token FROM remote_relay";
    let row = connection.query_row(sql, [], |row| Ok((row.get::<_, String>(0)?, row.get(1)?))).optional()?;
    row.map(|(url, token)| Ok(Relay { url: check_url(&url)?, token })).transpose()
}

pub(crate) fn save_relay(connection: &Connection, relay: Option<&Relay>) -> Result<()> {
    connection.execute("DELETE FROM remote_relay", [])?;
    if let Some(Relay { url, token }) = relay {
        let sql = "INSERT INTO remote_relay (only_one, url, token) VALUES (1, ?1, ?2)";
        connection.execute(sql, params![url.as_str(), token])?;
    }
    Ok(())
}

pub(crate) fn client_of(connection: &Connection, key: PublicKey) -> Result<Option<ClientId>> {
    let sql = "SELECT client FROM remote_apps WHERE key = ?1";
    let client = connection.query_row(sql, [key.to_string()], |row| row.get::<_, String>(0)).optional()?;
    client.map(|client| client.parse().map_err(Error::internal)).transpose()
}

/// In place of an earlier key of the same app.
pub(crate) fn save_key(connection: &Connection, key: PublicKey, client: ClientId) -> Result<()> {
    connection.execute("DELETE FROM remote_apps WHERE client = ?1", [client.to_string()])?;
    let sql = "INSERT INTO remote_apps (key, client) VALUES (?1, ?2)";
    connection.execute(sql, [key.to_string(), client.to_string()])?;
    Ok(())
}

pub(crate) fn remove_key(connection: &Connection, key: PublicKey) -> Result<()> {
    connection.execute("DELETE FROM remote_apps WHERE key = ?1", [key.to_string()])?;
    Ok(())
}

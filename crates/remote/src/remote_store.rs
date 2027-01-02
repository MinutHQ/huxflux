use huxflux_kernel::{ClientId, Error, Result};
use huxflux_tunnel::{PublicKey, SignedIn};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};
use url::Url;

use crate::remote_model::{Relay, check_url};

pub(crate) fn relay(connection: &Connection) -> Result<Option<Relay>> {
    let sql = "SELECT url, unseal(token, 'relay-token'), unseal(refresh, 'relay-refresh'), account
               FROM remote_relay";
    let read = |row: &Row<'_>| {
        let signed_in: (Option<String>, Option<String>) = (row.get(2)?, row.get(3)?);
        Ok((row.get::<_, String>(0)?, row.get(1)?, signed_in))
    };
    let Some((url, token, signed_in)) = connection.query_row(sql, [], read).optional()? else {
        return Ok(None);
    };
    let signed_in = signed_in.0.zip(signed_in.1).map(|(refresh, account)| SignedIn { refresh, account });
    Ok(Some(Relay { url: check_url(&url)?, token, signed_in }))
}

pub(crate) fn save_relay(connection: &Connection, relay: Option<&Relay>) -> Result<()> {
    connection.execute("DELETE FROM remote_relay", [])?;
    if let Some(Relay { url, token, signed_in }) = relay {
        let sql = "INSERT INTO remote_relay (only_one, url, token, refresh, account)
             VALUES (1, ?1, seal(?2, 'relay-token'), seal(?3, 'relay-refresh'), ?4)";
        let refresh = signed_in.as_ref().map(|signed_in| &signed_in.refresh);
        let account = signed_in.as_ref().map(|signed_in| &signed_in.account);
        connection.execute(sql, params![url.as_str(), token, refresh, account])?;
    }
    Ok(())
}

/// The hub no longer needs this sign-in. `Remote::sign_in_ended` says so once this is saved.
pub(crate) fn end_sign_in(connection: &Connection, url: &Url, refresh: &str, now: Timestamp) -> Result<()> {
    let sql = "INSERT INTO remote_ended (refresh, url, since_ms) SELECT seal(?1, 'ended'), ?2, ?3
               WHERE NOT EXISTS (SELECT 1 FROM remote_ended WHERE unseal(refresh, 'ended') = ?1)";
    connection.execute(sql, params![refresh, url.as_str(), now.as_millisecond()])?;
    Ok(())
}

/// Forgets those from before `oldest_ms`.
pub(crate) fn ended(connection: &Connection, oldest_ms: i64) -> Result<Vec<(Url, String)>> {
    connection.execute("DELETE FROM remote_ended WHERE since_ms < ?1", [oldest_ms])?;
    let mut select =
        connection.prepare_cached("SELECT url, unseal(refresh, 'ended') FROM remote_ended ORDER BY 2")?;
    let rows = select.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?;
    rows.map(|row| row.map_err(Error::from).and_then(|(url, refresh)| Ok((check_url(&url)?, refresh))))
        .collect()
}

pub(crate) fn forget_ended(connection: &Connection, refresh: &str) -> Result<()> {
    connection.execute("DELETE FROM remote_ended WHERE unseal(refresh, 'ended') = ?1", [refresh])?;
    Ok(())
}

/// Changes nothing if the user has chosen another relay or signed in since.
pub(crate) fn set_signed_out(connection: &Connection, relay: &Relay, signed_out: bool) -> Result<()> {
    let sql = "UPDATE remote_relay SET signed_out = ?1
               WHERE unseal(token, 'relay-token') = ?2 AND unseal(refresh, 'relay-refresh') IS ?3";
    let refresh = relay.signed_in.as_ref().map(|signed_in| &signed_in.refresh);
    connection.execute(sql, params![signed_out, relay.token, refresh])?;
    Ok(())
}

pub(crate) fn signed_out(connection: &Connection) -> Result<Option<Url>> {
    let sql = "SELECT url FROM remote_relay WHERE signed_out";
    let url: Option<String> = connection.query_row(sql, [], |row| row.get(0)).optional()?;
    url.map(|url| check_url(&url)).transpose()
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

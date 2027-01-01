use huxflux_kernel::{ConnectRequestId, ConnectionId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    access_connect_model::{ConnectRequest, NewConnectRequest, SignIn, Waiting},
    access_connections_store::broken,
};

fn parsed<T: std::str::FromStr>(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<T>>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    row.get::<_, Option<String>>(column)?.map(|text| text.parse()).transpose().map_err(broken)
}

fn waiting(row: &Row<'_>) -> rusqlite::Result<Waiting> {
    let redirect: url::Url = row.get::<_, String>("redirect")?.parse().map_err(broken)?;
    let request = ConnectRequest {
        id: row.get::<_, String>("id")?.parse().map_err(broken)?,
        name: row.get("name")?,
        picture: parsed(row, "picture")?,
        address: row.get("address")?,
        returns_to: redirect.host_str().unwrap_or_default().into(),
        asked_at_ms: row.get("asked_at_ms")?,
        ends_at_ms: row.get("ends_at_ms")?,
    };
    Ok(Waiting {
        request,
        client: row.get("client")?,
        code: row.get("code")?,
        redirect,
        state: row.get("state")?,
        challenge: row.get("challenge")?,
        audience: row.get("audience")?,
        is_declined: row.get("declined")?,
        connection: parsed(row, "connection")?,
        is_given: row.get::<_, Option<String>>("grant_hash")?.is_some(),
        is_used: row.get("used")?,
    })
}

pub(crate) fn add(
    connection: &Connection,
    request: &ConnectRequest,
    new: &NewConnectRequest,
    code: &str,
    page_hash: &str,
) -> Result<()> {
    connection.execute(
        "INSERT INTO access_connect_requests (id, page_hash, code, client, address, name, picture, redirect, state,
             challenge, audience, asked_at_ms, ends_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            request.id.to_string(),
            page_hash,
            code,
            new.client,
            request.address,
            request.name,
            request.picture.map(|picture| picture.to_string()),
            new.redirect.as_str(),
            new.state,
            new.challenge,
            new.audience,
            request.asked_at_ms,
            request.ends_at_ms,
        ],
    )?;
    Ok(())
}

/// The oldest first.
pub(crate) fn all(connection: &Connection) -> Result<Vec<Waiting>> {
    let sql = "SELECT * FROM access_connect_requests ORDER BY id";
    Ok(connection.prepare_cached(sql)?.query_map([], waiting)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn count(connection: &Connection) -> Result<i64> {
    Ok(connection.query_row("SELECT count(*) FROM access_connect_requests", [], |row| row.get(0))?)
}

pub(crate) fn of_page(connection: &Connection, page_hash: &str) -> Result<Option<Waiting>> {
    let sql = "SELECT * FROM access_connect_requests WHERE page_hash = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([page_hash], waiting).optional()?)
}

pub(crate) fn of_grant(connection: &Connection, grant_hash: &str) -> Result<Option<Waiting>> {
    let sql = "SELECT * FROM access_connect_requests WHERE grant_hash = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([grant_hash], waiting).optional()?)
}

pub(crate) fn decline(connection: &Connection, id: ConnectRequestId) -> Result<()> {
    connection.execute("UPDATE access_connect_requests SET declined = 1 WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub(crate) fn allow(
    connection: &Connection,
    id: ConnectRequestId,
    allowed: ConnectionId,
    ends_at_ms: i64,
) -> Result<()> {
    let sql = "UPDATE access_connect_requests SET connection = ?2, ends_at_ms = ?3 WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), allowed.to_string(), ends_at_ms])?;
    Ok(())
}

pub(crate) fn give(connection: &Connection, id: ConnectRequestId, grant_hash: &str) -> Result<()> {
    let sql = "UPDATE access_connect_requests SET grant_hash = ?2 WHERE id = ?1";
    connection.execute(sql, [&id.to_string(), grant_hash])?;
    Ok(())
}

pub(crate) fn mark_used(connection: &Connection, id: ConnectRequestId) -> Result<()> {
    connection.execute("UPDATE access_connect_requests SET used = 1 WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, id: ConnectRequestId) -> Result<()> {
    connection.execute("DELETE FROM access_connect_requests WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub(crate) fn save_sign_in(connection: &Connection, one: &SignIn, family_hash: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO access_sign_ins (connection, client, audience, family_hash, refresh_hash, refresh_ends_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (connection) DO UPDATE SET refresh_hash = ?5, refresh_ends_at_ms = ?6",
        params![
            one.connection.to_string(),
            one.client,
            one.audience,
            family_hash,
            one.refresh_hash,
            one.refresh_ends_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn sign_in(connection: &Connection, family_hash: &str) -> Result<Option<SignIn>> {
    let sql = "SELECT * FROM access_sign_ins WHERE family_hash = ?1";
    let read = |row: &Row<'_>| {
        Ok(SignIn {
            connection: row.get::<_, String>("connection")?.parse().map_err(broken)?,
            client: row.get("client")?,
            audience: row.get("audience")?,
            refresh_hash: row.get("refresh_hash")?,
            refresh_ends_at_ms: row.get("refresh_ends_at_ms")?,
        })
    };
    Ok(connection.prepare_cached(sql)?.query_row([family_hash], read).optional()?)
}

/// With all of its tokens.
pub(crate) fn sign_out(connection: &Connection, id: ConnectionId) -> Result<()> {
    connection.execute("DELETE FROM access_sign_ins WHERE connection = ?1", [id.to_string()])?;
    Ok(())
}

/// Forgets those that have ended.
pub(crate) fn add_token(
    connection: &Connection,
    hash: &str,
    of: ConnectionId,
    (now_ms, ends_at_ms): (i64, i64),
) -> Result<()> {
    connection.execute("DELETE FROM access_tokens WHERE ends_at_ms <= ?1", [now_ms])?;
    let sql = "INSERT INTO access_tokens (hash, connection, ends_at_ms) VALUES (?1, ?2, ?3)";
    connection.execute(sql, params![hash, of.to_string(), ends_at_ms])?;
    Ok(())
}

/// Whose this token is, which client has it and what it is for.
pub(crate) fn of_token(
    connection: &Connection,
    hash: &str,
    now_ms: i64,
) -> Result<Option<(ConnectionId, String, String)>> {
    let sql = "SELECT s.connection, s.client, s.audience FROM access_tokens t
               JOIN access_sign_ins s ON s.connection = t.connection
               WHERE t.hash = ?1 AND t.ends_at_ms > ?2";
    let read = |row: &Row<'_>| {
        Ok((
            row.get::<_, String>("connection")?.parse().map_err(broken)?,
            row.get("client")?,
            row.get("audience")?,
        ))
    };
    Ok(connection.prepare_cached(sql)?.query_row(params![hash, now_ms], read).optional()?)
}

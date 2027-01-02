use huxflux_kernel::{ClientId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::access_model::{Client, Device};

fn client(row: &Row<'_>) -> rusqlite::Result<Client> {
    let id = row.get::<_, String>("id")?.parse();
    Ok(Client {
        id: id.map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))?,
        name: row.get("name")?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

pub(crate) fn clients(connection: &Connection) -> Result<Vec<Client>> {
    let mut statement = connection.prepare_cached("SELECT * FROM access_clients ORDER BY id")?;
    let clients = statement.query_map([], client)?.collect::<rusqlite::Result<_>>()?;
    Ok(clients)
}

pub(crate) fn client_with_token(connection: &Connection, token_hash: &str) -> Result<Option<Client>> {
    let found = connection
        .prepare_cached("SELECT * FROM access_clients WHERE token_hash = ?1")?
        .query_row([token_hash], client)
        .optional()?;
    Ok(found)
}

pub(crate) fn add_client(connection: &Connection, client: &Client, token_hash: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO access_clients (id, name, token_hash, created_at_ms) VALUES (?1, ?2, ?3, ?4)",
        params![client.id.to_string(), client.name, token_hash, client.created_at_ms],
    )?;
    Ok(())
}

pub(crate) fn remove_client(connection: &Connection, id: ClientId) -> Result<bool> {
    Ok(connection.execute("DELETE FROM access_clients WHERE id = ?1", [id.to_string()])? > 0)
}

pub(crate) fn add_code(
    connection: &Connection,
    code_hash: &str,
    device: Device,
    expires_at_ms: i64,
) -> Result<()> {
    connection.execute(
        "INSERT INTO access_pairing_codes (code_hash, device, expires_at_ms) VALUES (?1, ?2, ?3)",
        params![code_hash, device.as_str(), expires_at_ms],
    )?;
    Ok(())
}

/// Also forgets every expired code.
pub(crate) fn use_code(
    connection: &Connection,
    code_hash: &str,
    device: Device,
    now_ms: i64,
) -> Result<bool> {
    connection.execute("DELETE FROM access_pairing_codes WHERE expires_at_ms <= ?1", [now_ms])?;
    let sql = "DELETE FROM access_pairing_codes WHERE code_hash = ?1 AND device = ?2";
    Ok(connection.execute(sql, [code_hash, device.as_str()])? > 0)
}

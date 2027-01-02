use huxflux_kernel::{ConnectionId, OutsideRequestId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    connections_events::Interest,
    connections_store::{broken, id, maybe_id},
    connections_webhooks_model::{Delivery, Message, Webhook},
};

const COLUMNS: &str = "SELECT id, connection, name, request, unseal(url, id) AS url, unseal(secrets, id) AS secrets,
                       expires_at_ms, is_active, last_at_ms, last_error, failed_since_ms FROM connections_webhooks";

fn webhook(row: &Row<'_>) -> rusqlite::Result<Webhook> {
    Ok(Webhook {
        id: row.get("id")?,
        interest: Interest {
            connection: id(row, "connection")?,
            name: row.get("name")?,
            request: maybe_id(row, "request")?,
        },
        url: row.get::<_, String>("url")?.parse().map_err(broken)?,
        secrets: serde_json::from_str(&row.get::<_, String>("secrets")?).map_err(broken)?,
        expires_at_ms: row.get("expires_at_ms")?,
        delivery: Delivery {
            is_active: row.get("is_active")?,
            last_at_ms: row.get("last_at_ms")?,
            last_error: row.get("last_error")?,
            failed_since_ms: row.get("failed_since_ms")?,
        },
    })
}

pub(crate) fn save(connection: &Connection, one: &Webhook) -> Result<()> {
    let sql = "INSERT INTO connections_webhooks (id, connection, name, request, url, secrets, expires_at_ms)
               VALUES (?1, ?2, ?3, ?4, seal(?5, ?1), seal(?6, ?1), ?7)
               ON CONFLICT (id) DO UPDATE SET secrets = excluded.secrets, expires_at_ms = excluded.expires_at_ms";
    connection.execute(
        sql,
        params![
            one.id,
            one.interest.connection.to_string(),
            one.interest.name,
            one.interest.request.map(|id| id.to_string()),
            one.url.as_str(),
            serde_json::to_string(&one.secrets)?,
            one.expires_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn find(connection: &Connection, id: &str) -> Result<Option<Webhook>> {
    let mut statement = connection.prepare_cached(&format!("{COLUMNS} WHERE id = ?1"))?;
    Ok(statement.query_row([id], webhook).optional()?)
}

pub(crate) fn all(connection: &Connection) -> Result<Vec<Webhook>> {
    let mut statement = connection.prepare_cached(&format!("{COLUMNS} ORDER BY id"))?;
    Ok(statement.query_map([], webhook)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn count(connection: &Connection, owner: ConnectionId) -> Result<usize> {
    let sql = "SELECT count(*) FROM connections_webhooks WHERE connection = ?1";
    Ok(connection.query_row(sql, [owner.to_string()], |row| row.get(0))?)
}

/// Those that want to hear about this.
pub(crate) fn interested(
    connection: &Connection,
    owner: ConnectionId,
    name: &str,
    request: Option<OutsideRequestId>,
    now_ms: i64,
) -> Result<Vec<String>> {
    let sql = "SELECT id FROM connections_webhooks WHERE connection = ?1 AND name = ?2
               AND (request IS NULL OR request = ?3) AND expires_at_ms > ?4";
    let values = params![owner.to_string(), name, request.map(|id| id.to_string()), now_ms];
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_map(values, |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// With everything that was on its way. Returns whether there was one.
pub(crate) fn remove(connection: &Connection, id: &str) -> Result<bool> {
    Ok(connection.execute("DELETE FROM connections_webhooks WHERE id = ?1", [id])? > 0)
}

pub(crate) fn add_message(connection: &Connection, webhook: &str, message: &Message) -> Result<()> {
    let sql = "INSERT INTO connections_webhook_calls (webhook, id, seq, body, added_at_ms, due_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?5)";
    let Message { id, seq, body, added_at_ms, failures: _ } = message;
    connection.prepare_cached(sql)?.execute(params![webhook, id, seq, body, added_at_ms])?;
    Ok(())
}

/// How many are on their way, and the number of the first.
pub(crate) fn waiting(connection: &Connection, webhook: &str) -> Result<(usize, Option<u64>)> {
    let sql = "SELECT count(*), min(seq) FROM connections_webhook_calls WHERE webhook = ?1";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_row([webhook], |row| Ok((row.get(0)?, row.get(1)?)))?)
}

pub(crate) fn drop_messages(connection: &Connection, webhook: &str) -> Result<()> {
    connection.execute("DELETE FROM connections_webhook_calls WHERE webhook = ?1", [webhook])?;
    Ok(())
}

pub(crate) fn message(connection: &Connection, webhook: &str, id: &str) -> Result<Option<Message>> {
    let sql = "SELECT id, seq, body, added_at_ms, failures FROM connections_webhook_calls
               WHERE webhook = ?1 AND id = ?2";
    let read = |row: &Row<'_>| {
        Ok(Message {
            id: row.get(0)?,
            seq: row.get(1)?,
            body: row.get(2)?,
            added_at_ms: row.get(3)?,
            failures: row.get(4)?,
        })
    };
    Ok(connection.prepare_cached(sql)?.query_row([webhook, id], read).optional()?)
}

/// The next ones of each webhook, so that one with many of them takes no place from the others.
pub(crate) fn due(
    connection: &Connection,
    now_ms: i64,
    each: u32,
) -> Result<Vec<(ConnectionId, String, String)>> {
    let sql = "SELECT connection, webhook, id FROM (
                   SELECT w.connection, c.webhook, c.id, c.due_at_ms,
                          row_number() OVER (PARTITION BY c.webhook ORDER BY c.due_at_ms, c.seq) AS place
                   FROM connections_webhook_calls c JOIN connections_webhooks w ON w.id = c.webhook
                   WHERE c.due_at_ms <= ?1 AND w.is_active AND w.expires_at_ms > ?1)
               WHERE place <= ?2 ORDER BY due_at_ms, webhook, place";
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map(params![now_ms, each], |row| {
        Ok((id(row, "connection")?, row.get("webhook")?, row.get("id")?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// When there is something to do again after `now_ms`: a call, or a webhook that ends.
pub(crate) fn next_due(connection: &Connection, now_ms: i64) -> Result<Option<i64>> {
    let sql = "SELECT min(at_ms) FROM (
                   SELECT min(c.due_at_ms) AS at_ms FROM connections_webhook_calls c
                   JOIN connections_webhooks w ON w.id = c.webhook WHERE w.is_active AND c.due_at_ms > ?1
                   UNION ALL SELECT min(expires_at_ms) FROM connections_webhooks WHERE expires_at_ms > ?1)";
    Ok(connection.prepare_cached(sql)?.query_row([now_ms], |row| row.get(0))?)
}

pub(crate) fn remove_message(connection: &Connection, webhook: &str, id: &str) -> Result<()> {
    let sql = "DELETE FROM connections_webhook_calls WHERE webhook = ?1 AND id = ?2";
    connection.prepare_cached(sql)?.execute([webhook, id])?;
    Ok(())
}

pub(crate) fn try_again(
    connection: &Connection,
    webhook: &str,
    id: &str,
    failures: usize,
    due_at_ms: i64,
) -> Result<()> {
    let sql =
        "UPDATE connections_webhook_calls SET failures = ?3, due_at_ms = ?4 WHERE webhook = ?1 AND id = ?2";
    connection.prepare_cached(sql)?.execute(params![webhook, id, failures, due_at_ms])?;
    Ok(())
}

pub(crate) fn save_delivery(connection: &Connection, webhook: &str, delivery: &Delivery) -> Result<()> {
    let sql = "UPDATE connections_webhooks SET is_active = ?2, last_at_ms = ?3, last_error = ?4,
               failed_since_ms = ?5 WHERE id = ?1";
    let Delivery { is_active, last_at_ms, last_error, failed_since_ms } = delivery;
    let values = params![webhook, is_active, last_at_ms, last_error, failed_since_ms];
    connection.prepare_cached(sql)?.execute(values)?;
    Ok(())
}

/// All of them at once, because the client says that its receiver is there.
pub(crate) fn hurry(connection: &Connection, webhook: &str, now_ms: i64) -> Result<()> {
    let sql = "UPDATE connections_webhook_calls SET failures = 0, due_at_ms = ?2 WHERE webhook = ?1";
    connection.execute(sql, params![webhook, now_ms])?;
    Ok(())
}

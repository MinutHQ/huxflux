use std::{collections::BTreeSet, str::FromStr};

use huxflux_kernel::{ClientId, DeviceId, NotificationId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde_json::Value;

use crate::{
    notifications_model::{Choice, Device, Message, MessageState},
    notifications_notice::Topic,
    notifications_quiet::QuietHours,
};

fn parsed<T: FromStr>(text: &str) -> rusqlite::Result<T>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    text.parse().map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))
}

fn unknown(text: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, format!("unknown value {text}").into())
}

fn device(row: &Row<'_>) -> rusqlite::Result<Device> {
    let client: Option<String> = row.get("client")?;
    Ok(Device {
        id: parsed(&row.get::<_, String>("id")?)?,
        client: client.map(|client| parsed(&client)).transpose()?,
        name: row.get("name")?,
        way: row.get("way")?,
        can_take_back: row.get("can_take_back")?,
        problem: row.get("problem")?,
        added_at_ms: row.get("added_at_ms")?,
    })
}

fn message(row: &Row<'_>) -> rusqlite::Result<Message> {
    let state: String = row.get("state")?;
    let known = MessageState::ALL.into_iter().find(|known| known.as_str() == state);
    Ok(Message {
        id: parsed(&row.get::<_, String>("id")?)?,
        device: parsed(&row.get::<_, String>("device")?)?,
        state: known.ok_or_else(|| unknown(&state))?,
        due_at_ms: row.get("due_at_ms")?,
        attempts: row.get("attempts")?,
    })
}

pub(crate) fn devices(connection: &Connection) -> Result<Vec<Device>> {
    let mut statement = connection.prepare_cached("SELECT * FROM notifications_devices ORDER BY id")?;
    Ok(statement.query_map([], device)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn find_device(connection: &Connection, id: DeviceId) -> Result<Option<Device>> {
    let mut statement = connection.prepare_cached("SELECT * FROM notifications_devices WHERE id = ?1")?;
    Ok(statement.query_row([id.to_string()], device).optional()?)
}

pub(crate) fn device_of(connection: &Connection, client: ClientId, way: &str) -> Result<Option<DeviceId>> {
    let sql = "SELECT id FROM notifications_devices WHERE client = ?1 AND way = ?2";
    let id: Option<String> =
        connection.query_row(sql, [&client.to_string(), way], |row| row.get(0)).optional()?;
    Ok(id.map(|id| parsed(&id)).transpose()?)
}

pub(crate) fn address(connection: &Connection, id: DeviceId) -> Result<Value> {
    let sql = "SELECT unseal(address, id) FROM notifications_devices WHERE id = ?1";
    let text: String = connection.query_row(sql, [id.to_string()], |row| row.get(0))?;
    Ok(serde_json::from_str(&text)?)
}

pub(crate) fn save_device(connection: &Connection, device: &Device, address: &Value) -> Result<()> {
    connection.execute(
        "INSERT INTO notifications_devices (id, client, name, way, address, can_take_back, problem, added_at_ms)
         VALUES (?1, ?2, ?3, ?4, seal(?5, ?1), ?6, ?7, ?8)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, address = excluded.address,
             can_take_back = excluded.can_take_back, problem = excluded.problem",
        params![
            device.id.to_string(),
            device.client.map(|client| client.to_string()),
            device.name,
            device.way,
            address.to_string(),
            device.can_take_back,
            device.problem,
            device.added_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn save_problem(connection: &Connection, id: DeviceId, problem: Option<&str>) -> Result<bool> {
    let sql = "UPDATE notifications_devices SET problem = ?2 WHERE id = ?1 AND problem IS NOT ?2";
    Ok(connection.execute(sql, params![id.to_string(), problem])? > 0)
}

/// With its messages.
pub(crate) fn remove_device(connection: &Connection, id: DeviceId) -> Result<bool> {
    Ok(connection.execute("DELETE FROM notifications_devices WHERE id = ?1", [id.to_string()])? > 0)
}

pub(crate) fn known(connection: &Connection) -> Result<BTreeSet<String>> {
    let mut statement = connection.prepare_cached("SELECT key FROM notifications_known")?;
    Ok(statement.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn know(connection: &Connection, key: &str) -> Result<()> {
    connection.prepare_cached("INSERT INTO notifications_known (key) VALUES (?1)")?.execute([key])?;
    Ok(())
}

pub(crate) fn forget(connection: &Connection, key: &str) -> Result<()> {
    connection.prepare_cached("DELETE FROM notifications_known WHERE key = ?1")?.execute([key])?;
    Ok(())
}

pub(crate) fn find_message(connection: &Connection, id: NotificationId) -> Result<Option<Message>> {
    let mut statement = connection.prepare_cached("SELECT * FROM notifications_messages WHERE id = ?1")?;
    Ok(statement.query_row([id.to_string()], message).optional()?)
}

pub(crate) fn save_message(connection: &Connection, message: &Message, now_ms: i64) -> Result<()> {
    let sql = "INSERT INTO notifications_messages (id, device, state, due_at_ms, attempts, made_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)
               ON CONFLICT (id) DO UPDATE SET state = excluded.state, due_at_ms = excluded.due_at_ms,
                   attempts = excluded.attempts";
    let (id, device) = (message.id.to_string(), message.device.to_string());
    connection.prepare_cached(sql)?.execute(params![
        id,
        device,
        message.state.as_str(),
        message.due_at_ms,
        message.attempts,
        now_ms
    ])?;
    Ok(())
}

pub(crate) fn remove_message(connection: &Connection, id: NotificationId) -> Result<()> {
    connection.execute("DELETE FROM notifications_messages WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

/// One that more can be added to, because nothing of it left the hub.
pub(crate) fn unsent_message(connection: &Connection, device: DeviceId) -> Result<Option<Message>> {
    let sql = "SELECT * FROM notifications_messages WHERE device = ?1 AND state = 'planned' AND attempts = 0";
    Ok(connection.prepare_cached(sql)?.query_row([device.to_string()], message).optional()?)
}

pub(crate) fn due(connection: &Connection, now_ms: i64) -> Result<Vec<Message>> {
    let sql = "SELECT * FROM notifications_messages
               WHERE state IN ('planned', 'taking_back') AND due_at_ms <= ?1 ORDER BY due_at_ms, id";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_map([now_ms], message)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn next_due(connection: &Connection) -> Result<Option<i64>> {
    let sql = "SELECT min(due_at_ms) FROM notifications_messages WHERE state IN ('planned', 'taking_back')";
    Ok(connection.prepare_cached(sql)?.query_row([], |row| row.get(0))?)
}

/// After quiet hours changed, those that were postponed are looked at again.
pub(crate) fn plan_again(connection: &Connection, now_ms: i64) -> Result<()> {
    let sql = "UPDATE notifications_messages SET due_at_ms = ?1 WHERE state = 'planned' AND attempts = 0";
    connection.execute(sql, [now_ms])?;
    Ok(())
}

/// After a start, nobody can say whether these arrived.
pub(crate) fn assume_sent(connection: &Connection) -> Result<()> {
    connection.execute("UPDATE notifications_messages SET state = 'sent' WHERE state = 'sending'", [])?;
    Ok(())
}

pub(crate) fn remove_sent(connection: &Connection, before_ms: i64) -> Result<()> {
    let sql = "DELETE FROM notifications_messages WHERE state = 'sent' AND made_at_ms < ?1";
    connection.prepare_cached(sql)?.execute([before_ms])?;
    Ok(())
}

/// Messages about nothing that still waits, except those that are on their way.
pub(crate) fn solved(connection: &Connection) -> Result<Vec<Message>> {
    let sql = "SELECT * FROM notifications_messages m WHERE state IN ('planned', 'sent')
               AND NOT EXISTS (SELECT 1 FROM notifications_about WHERE message = m.id)";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_map([], message)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn about(connection: &Connection, message: NotificationId) -> Result<BTreeSet<String>> {
    let mut statement =
        connection.prepare_cached("SELECT key FROM notifications_about WHERE message = ?1")?;
    Ok(statement.query_map([message.to_string()], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn add_about(connection: &Connection, message: NotificationId, key: &str) -> Result<()> {
    let sql = "INSERT INTO notifications_about (message, key) VALUES (?1, ?2)";
    connection.prepare_cached(sql)?.execute([&message.to_string(), key])?;
    Ok(())
}

/// What any device was told about, or will be.
pub(crate) fn announced(connection: &Connection) -> Result<BTreeSet<String>> {
    let mut statement = connection.prepare_cached("SELECT key FROM notifications_about")?;
    Ok(statement.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn remove_about(connection: &Connection, key: &str) -> Result<()> {
    connection.prepare_cached("DELETE FROM notifications_about WHERE key = ?1")?.execute([key])?;
    Ok(())
}

pub(crate) fn choices(connection: &Connection) -> Result<Vec<Choice>> {
    let mut statement = connection.prepare_cached("SELECT * FROM notifications_choices")?;
    let choice = |row: &Row<'_>| {
        let kind: String = row.get("kind")?;
        let kind = match kind.as_str() {
            "" => None,
            text => Some(Topic::parse(text).ok_or_else(|| unknown(&kind))?),
        };
        Ok(Choice { scope: parsed(&row.get::<_, String>("scope")?)?, kind, wanted: row.get("wanted")? })
    };
    Ok(statement.query_map([], choice)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn save_choice(
    connection: &Connection,
    scope: &str,
    kind: Option<Topic>,
    wanted: Option<bool>,
) -> Result<()> {
    let kind = kind.map_or("", Topic::as_str);
    match wanted {
        Some(wanted) => connection.execute(
            "INSERT OR REPLACE INTO notifications_choices (scope, kind, wanted) VALUES (?1, ?2, ?3)",
            params![scope, kind, wanted],
        )?,
        None => connection
            .execute("DELETE FROM notifications_choices WHERE scope = ?1 AND kind = ?2", [scope, kind])?,
    };
    Ok(())
}

pub(crate) fn quiet_hours(connection: &Connection) -> Result<Option<QuietHours>> {
    let mut statement = connection.prepare_cached("SELECT hours FROM notifications_quiet_hours")?;
    let text: Option<String> = statement.query_row([], |row| row.get(0)).optional()?;
    Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
}

pub(crate) fn save_quiet_hours(connection: &Connection, hours: Option<&QuietHours>) -> Result<()> {
    connection.execute("DELETE FROM notifications_quiet_hours", [])?;
    if let Some(hours) = hours {
        let sql = "INSERT INTO notifications_quiet_hours (only_one, hours) VALUES (1, ?1)";
        connection.execute(sql, [serde_json::to_string(hours)?])?;
    }
    Ok(())
}

use huxflux_kernel::{ApiKey, Error, Result, TaskId, TrackerId};
use rusqlite::{Connection, Params, Row, params, types::Type};
use serde::de::DeserializeOwned;

use crate::{
    trackers_saved::{Link, Saved, State},
    trackers_tracker::Access,
};

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn json<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(column)?).map_err(broken)
}

fn many<T>(
    connection: &Connection,
    sql: &str,
    values: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut query = connection.prepare_cached(sql)?;
    let rows = query.query_map(values, read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn connection_row(row: &Row<'_>) -> rusqlite::Result<Saved> {
    let state: State = json(row, "state")?;
    let key: String = row.get("key")?;
    let address: Option<String> = row.get("address")?;
    let access = Access {
        address: address.map(|text| text.parse()).transpose().map_err(broken)?,
        account: row.get("account")?,
        key: ApiKey::try_from(key).map_err(|_| broken(std::fmt::Error))?,
        person: state.person.as_ref().map(|(id, _)| id.clone()),
    };
    Ok(Saved {
        id: row.get::<_, String>("id")?.parse().map_err(broken)?,
        tracker: row.get("tracker")?,
        access,
        settings: json(row, "settings")?,
        state,
    })
}

pub(crate) fn connections(connection: &Connection) -> Result<Vec<Saved>> {
    many(connection, "SELECT * FROM trackers_connections ORDER BY id", [], connection_row)
}

pub(crate) fn connection(connection: &Connection, id: TrackerId) -> Result<Option<Saved>> {
    let sql = "SELECT * FROM trackers_connections WHERE id = ?1";
    Ok(many(connection, sql, [id.to_string()], connection_row)?.pop())
}

pub(crate) fn save_connection(connection: &Connection, saved: &Saved) -> Result<()> {
    let Saved { id, tracker, access, settings, state } = saved;
    connection.execute(
        "INSERT INTO trackers_connections (id, tracker, address, account, key, settings, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (id) DO UPDATE SET key = excluded.key, settings = excluded.settings, state = excluded.state",
        params![
            id.to_string(),
            tracker,
            access.address.as_ref().map(ToString::to_string),
            access.account,
            access.key.reveal(),
            serde_json::to_string(settings)?,
            serde_json::to_string(state)?,
        ],
    )?;
    Ok(())
}

/// Its links go with it.
pub(crate) fn remove_connection(connection: &Connection, id: TrackerId) -> Result<()> {
    connection.execute("DELETE FROM trackers_connections WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

fn link_row(row: &Row<'_>) -> rusqlite::Result<Link> {
    Ok(Link {
        task: row.get::<_, String>("task")?.parse().map_err(broken)?,
        connection: row.get::<_, String>("connection")?.parse().map_err(broken)?,
        key: row.get("key")?,
        issue: row.get("issue")?,
        state: json(row, "state")?,
    })
}

pub(crate) fn links(connection: &Connection, id: TrackerId) -> Result<Vec<Link>> {
    let sql = "SELECT * FROM trackers_links WHERE connection = ?1 ORDER BY task";
    many(connection, sql, [id.to_string()], link_row)
}

pub(crate) fn link(connection: &Connection, task: TaskId) -> Result<Option<Link>> {
    Ok(many(connection, "SELECT * FROM trackers_links WHERE task = ?1", [task.to_string()], link_row)?.pop())
}

pub(crate) fn is_linked(connection: &Connection, id: TrackerId, issue: &str) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM trackers_links WHERE connection = ?1 AND issue = ?2)";
    let found = connection.prepare_cached(sql)?.query_row([&id.to_string(), issue], |row| row.get(0));
    found.map_err(Error::from)
}

pub(crate) fn save_link(connection: &Connection, link: &Link) -> Result<()> {
    connection.execute(
        "INSERT INTO trackers_links (task, connection, key, issue, state) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (task) DO UPDATE SET key = excluded.key, issue = excluded.issue, state = excluded.state",
        params![
            link.task.to_string(),
            link.connection.to_string(),
            link.key,
            link.issue,
            serde_json::to_string(&link.state)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn remove_link(connection: &Connection, task: TaskId) -> Result<()> {
    connection.execute("DELETE FROM trackers_links WHERE task = ?1", [task.to_string()])?;
    Ok(())
}

pub(crate) fn has_comment(connection: &Connection, task: TaskId, remote: &str) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM trackers_comments WHERE task = ?1 AND remote = ?2)";
    connection
        .prepare_cached(sql)?
        .query_row([&task.to_string(), remote], |row| row.get(0))
        .map_err(Error::from)
}

pub(crate) fn add_comment(connection: &Connection, task: TaskId, remote: &str) -> Result<()> {
    let sql = "INSERT OR IGNORE INTO trackers_comments (task, remote) VALUES (?1, ?2)";
    connection.execute(sql, [&task.to_string(), remote])?;
    Ok(())
}

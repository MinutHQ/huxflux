use huxflux_kernel::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::{Serialize, de::DeserializeOwned};

use crate::updates_model::{Choices, Found, FoundRelease, Wanted};

const CHOICES: &str = "choices";
const FOUND: &str = "found";
const WANTED: &str = "wanted";
/// The one that the hub runs, as it was signed. Machines need it to check what they download.
const OWN: &str = "own";

fn read<T: DeserializeOwned>(connection: &Connection, name: &str) -> Result<Option<T>> {
    let sql = "SELECT content FROM updates_saved WHERE name = ?1";
    let saved: Option<String> =
        connection.prepare_cached(sql)?.query_row([name], |row| row.get(0)).optional()?;
    Ok(saved.map(|saved| serde_json::from_str(&saved)).transpose()?)
}

fn save<T: Serialize>(connection: &Connection, name: &str, content: &T) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO updates_saved (name, content) VALUES (?1, ?2)";
    connection.execute(sql, [name, &serde_json::to_string(content)?])?;
    Ok(())
}

pub(crate) fn choices(connection: &Connection) -> Result<Choices> {
    Ok(read(connection, CHOICES)?.unwrap_or_default())
}

pub(crate) fn save_choices(connection: &Connection, choices: Choices) -> Result<()> {
    save(connection, CHOICES, &choices)
}

pub(crate) fn found(connection: &Connection) -> Result<Option<Found>> {
    read(connection, FOUND)
}

pub(crate) fn save_found(connection: &Connection, found: &Found) -> Result<()> {
    save(connection, FOUND, found)
}

pub(crate) fn own(connection: &Connection) -> Result<Option<FoundRelease>> {
    read(connection, OWN)
}

pub(crate) fn save_own(connection: &Connection, own: &FoundRelease) -> Result<()> {
    save(connection, OWN, own)
}

pub(crate) fn wanted(connection: &Connection) -> Result<Option<Wanted>> {
    read(connection, WANTED)
}

pub(crate) fn save_wanted(connection: &Connection, wanted: &Wanted) -> Result<()> {
    save(connection, WANTED, wanted)
}

/// Returns whether there was one.
pub(crate) fn forget_wanted(connection: &Connection) -> Result<bool> {
    Ok(connection.execute("DELETE FROM updates_saved WHERE name = ?1", [WANTED])? > 0)
}

use std::path::Path;

use anyhow::{Context, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};

/// One schema change. Applied once, in the order given, and never edited after release.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    pub feature: &'static str,
    pub version: u32,
    pub sql: &'static str,
}

const EVENT_LOG: Migration = Migration {
    feature: "store",
    version: 1,
    sql: "CREATE TABLE events (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        at_ms INTEGER NOT NULL,
        topic TEXT NOT NULL,
        kind TEXT NOT NULL,
        actor TEXT,
        data TEXT NOT NULL
    ) STRICT;",
};

pub(crate) fn run(connection: &mut Connection, migrations: &[Migration]) -> anyhow::Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS migrations (
            feature TEXT NOT NULL, version INTEGER NOT NULL, checksum TEXT NOT NULL,
            PRIMARY KEY (feature, version)
        ) STRICT;",
    )?;
    for migration in std::iter::once(&EVENT_LOG).chain(migrations) {
        apply(connection, migration)
            .with_context(|| format!("migration {} {}", migration.feature, migration.version))?;
    }
    Ok(())
}

/// What a database has been through.
pub(crate) fn applied(path: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let mut all = connection.prepare("SELECT feature, checksum FROM migrations ORDER BY feature, version")?;
    let all = all.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(all.collect::<Result<_, _>>()?)
}

fn apply(connection: &mut Connection, migration: &Migration) -> anyhow::Result<()> {
    let Migration { feature, version, sql } = migration;
    let checksum = format!("{:x}", Sha256::digest(sql));
    let transaction = connection.transaction()?;
    let applied: Option<String> = transaction
        .query_row(
            "SELECT checksum FROM migrations WHERE feature = ?1 AND version = ?2",
            params![feature, version],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(applied) = applied {
        ensure!(applied == checksum, "was changed after it had been applied");
        return Ok(());
    }
    transaction.execute_batch(sql)?;
    transaction.execute(
        "INSERT INTO migrations (feature, version, checksum) VALUES (?1, ?2, ?3)",
        params![feature, version, checksum],
    )?;
    transaction.commit()?;
    Ok(())
}

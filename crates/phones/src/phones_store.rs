//! Which address belongs to which phone, and nothing about what was sent.

use std::{
    fs::OpenOptions,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::{Context, ensure};
use huxflux_kernel::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use tokio::task::spawn_blocking;

use crate::{
    phones_platform::{AppId, Platform},
    phones_seal::{Hash, Secret},
};

const VERSION: i64 = 1;
const SCHEMA: &str = include_str!("../migrations/0001_phones.sql");
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// An app registers again whenever it starts.
const KEEP_UNUSED_DAYS: i64 = 90;
const KEEP_UNPROVEN_DAYS: i64 = 7;
/// Makes room in larger steps, because each looks through all of them.
const DROP_AT_ONCE: u64 = 1000;

pub(crate) struct NewRow {
    pub(crate) address: Hash,
    pub(crate) app: AppId,
    pub(crate) sealed_token: Vec<u8>,
    pub(crate) hub_key: Vec<u8>,
}

pub(crate) struct Phone {
    pub(crate) app: AppId,
    pub(crate) sealed_token: Vec<u8>,
    pub(crate) hub_key: Vec<u8>,
    pub(crate) registered_at_ms: i64,
    pub(crate) is_proven: bool,
    used_on: i64,
}

#[derive(Clone)]
pub(crate) struct Store(Arc<Mutex<Connection>>);

impl Store {
    pub(crate) async fn open(path: &Path, secret: &Secret) -> anyhow::Result<Self> {
        let (path, check) = (path.to_owned(), secret.check()?);
        spawn_blocking(move || {
            let connection = open(&path, &check).with_context(|| format!("open {}", path.display()))?;
            Ok(Self(Arc::new(Mutex::new(connection))))
        })
        .await?
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T> {
        let connection = Arc::clone(&self.0);
        spawn_blocking(move || {
            let mut connection = connection.lock().unwrap_or_else(PoisonError::into_inner);
            let transaction = connection.transaction()?;
            let result = work(&transaction)?;
            transaction.commit()?;
            Ok(result)
        })
        .await?
    }

    /// `false` if there is no room, even without those that never got anything.
    pub(crate) async fn save(&self, row: NewRow, most: u64, now_ms: i64) -> Result<bool> {
        let NewRow { address, app, sealed_token, hub_key } = row;
        self.run(move |tx| {
            let again = "UPDATE phones_addresses SET token = ?2, registered_at_ms = ?3, used_on = ?4
                 WHERE address_hash = ?1";
            if tx.execute(again, params![address, sealed_token, now_ms, now_ms / DAY_MS])? == 1 {
                return Ok(true);
            }
            let count =
                || tx.query_row("SELECT count(*) FROM phones_addresses", [], |row| row.get::<_, u64>(0));
            if count()? >= most {
                let drop = "DELETE FROM phones_addresses WHERE address_hash IN (SELECT address_hash
                     FROM phones_addresses WHERE proven = 0 ORDER BY registered_at_ms LIMIT ?1)";
                if tx.execute(drop, [DROP_AT_ONCE.min(most / 10 + 1)])? == 0 {
                    return Ok(false);
                }
            }
            let new = "INSERT INTO phones_addresses
                 (address_hash, platform, app, sandbox, token, hub_key, registered_at_ms, used_on)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
            let platform = platform_name(app.platform);
            let day = now_ms / DAY_MS;
            tx.execute(
                new,
                params![address, platform, app.app, app.sandbox, sealed_token, hub_key, now_ms, day],
            )?;
            Ok(true)
        })
        .await
    }

    pub(crate) async fn find(&self, address: Hash) -> Result<Option<Phone>> {
        let sql = "SELECT platform, app, sandbox, token, hub_key, registered_at_ms, proven, used_on
             FROM phones_addresses WHERE address_hash = ?1";
        self.run(move |tx| {
            tx.query_row(sql, [address], |row| {
                let is_apple = row.get::<_, String>(0)? == platform_name(Platform::Apple);
                let platform = if is_apple { Platform::Apple } else { Platform::Google };
                Ok(Phone {
                    app: AppId { platform, app: row.get(1)?, sandbox: row.get(2)? },
                    sealed_token: row.get(3)?,
                    hub_key: row.get(4)?,
                    registered_at_ms: row.get(5)?,
                    is_proven: row.get(6)?,
                    used_on: row.get(7)?,
                })
            })
            .optional()
        })
        .await
    }

    /// Writes at most once a day for each.
    pub(crate) async fn used(&self, address: Hash, phone: &Phone, now_ms: i64) -> Result<()> {
        let day = now_ms / DAY_MS;
        if phone.is_proven && phone.used_on == day {
            return Ok(());
        }
        let sql = "UPDATE phones_addresses SET proven = 1, used_on = ?2 WHERE address_hash = ?1";
        self.run(move |tx| tx.execute(sql, params![address, day]).map(drop)).await
    }

    pub(crate) async fn remove(&self, address: Hash) -> Result<()> {
        let sql = "DELETE FROM phones_addresses WHERE address_hash = ?1";
        self.run(move |tx| tx.execute(sql, [address]).map(drop)).await
    }

    pub(crate) async fn tidy(&self, now_ms: i64) -> Result<usize> {
        let today = now_ms / DAY_MS;
        let sql = "DELETE FROM phones_addresses WHERE used_on < ?1 OR (proven = 0 AND used_on < ?2)";
        self.run(move |tx| tx.execute(sql, [today - KEEP_UNUSED_DAYS, today - KEEP_UNPROVEN_DAYS])).await
    }
}

const fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Apple => "apple",
        Platform::Google => "google",
    }
}

fn open(path: &Path, check: &str) -> anyhow::Result<Connection> {
    let mut create = OpenOptions::new();
    create.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut create, 0o600);
    create.open(path)?;
    let mut connection = Connection::open(path)?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    // So that the token of a phone that is gone doesn't stay in the file.
    connection.pragma_update(None, "secure_delete", true)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = transaction.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    ensure!(version <= VERSION, "it was made by a newer version");
    if version < VERSION {
        transaction.execute_batch(SCHEMA)?;
        transaction.pragma_update(None, "user_version", VERSION)?;
        transaction.execute("INSERT INTO phones_secret (only_one, made_from_it) VALUES (1, ?1)", [check])?;
    }
    let saved: String =
        transaction.query_row("SELECT made_from_it FROM phones_secret", [], |row| row.get(0))?;
    ensure!(saved == check, "it belongs to another secret. To use a new secret, start with a new file");
    transaction.commit()?;
    Ok(connection)
}

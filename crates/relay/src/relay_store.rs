//! What the relay remembers: who stays signed in, and its own secret.

use std::{
    fs::OpenOptions,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use anyhow::{Context, ensure};
use huxflux_kernel::{Result, random};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use tokio::task::spawn_blocking;

const VERSION: i64 = 1;
const SCHEMA: &str = include_str!("../migrations/0001_relay.sql");
/// The least recently used one ends when somebody signs in on more devices.
const SESSIONS_EACH: i64 = 50;

/// Someone whom the identity provider knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Person {
    /// From the provider and its own ID for them. Unlike an email address, it never goes to someone else.
    pub(crate) owner: String,
    pub(crate) email: String,
    /// Whether the provider also answers for the domain of the address.
    pub(crate) vouched: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub(crate) id: i64,
    pub(crate) person: Person,
}

#[derive(Clone)]
pub(crate) struct Store(Arc<Mutex<Connection>>);

impl Store {
    /// Returns the relay's secret too, which it makes the first time.
    pub(crate) async fn open(path: &Path) -> anyhow::Result<(Self, [u8; 32])> {
        let path = path.to_owned();
        spawn_blocking(move || {
            let opened = open(&path).with_context(|| format!("open {}", path.display()))?;
            Ok((Self(Arc::new(Mutex::new(opened.0))), opened.1))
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
            let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = work(&transaction)?;
            transaction.commit()?;
            Ok(result)
        })
        .await?
    }

    /// Whether it is the first time for this request.
    pub(crate) async fn signed_in(
        &self,
        request: String,
        person: Person,
        name: String,
        ends_at_ms: i64,
    ) -> Result<bool> {
        let sql = "INSERT INTO relay_sign_ins (request, owner, email, vouched, name, ends_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT DO NOTHING";
        self.run(move |tx| {
            let Person { owner, email, vouched } = person;
            Ok(tx.execute(sql, params![request, owner, email, vouched, name, ends_at_ms])? == 1)
        })
        .await
    }

    /// Works once for each request. `None` as long as nobody has signed in.
    pub(crate) async fn start_session(
        &self,
        request: String,
        token_hash: String,
        now: i64,
    ) -> Result<Option<Session>> {
        self.run(move |tx| {
            let taken = "UPDATE relay_sign_ins SET taken = 1
                 WHERE request = ?1 AND taken = 0 AND ends_at_ms > ?2 RETURNING owner, email, vouched, name";
            let read = |row: &Row<'_>| Ok((person(row, 0)?, row.get::<_, String>(3)?));
            let Some((person, name)) = tx.query_row(taken, params![request, now], read).optional()? else {
                return Ok(None);
            };
            let sql = "INSERT INTO relay_sessions (token_hash, owner, email, vouched, name, used_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
            let Person { owner, email, vouched } = &person;
            tx.execute(sql, params![token_hash, owner, email, vouched, name, now])?;
            let id = tx.last_insert_rowid();
            let too_many = "DELETE FROM relay_sessions WHERE owner = ?1 AND id NOT IN (
                 SELECT id FROM relay_sessions WHERE owner = ?1 ORDER BY used_at_ms DESC, id DESC LIMIT ?2)";
            tx.execute(too_many, params![owner, SESSIONS_EACH])?;
            Ok(Some(Session { id, person }))
        })
        .await
    }

    pub(crate) async fn use_session(&self, token_hash: String, now: i64) -> Result<Option<Session>> {
        let sql = "UPDATE relay_sessions SET used_at_ms = ?2 WHERE token_hash = ?1
             RETURNING owner, email, vouched, id";
        self.run(move |tx| tx.query_row(sql, params![token_hash, now], session).optional()).await
    }

    pub(crate) async fn session(&self, id: i64) -> Result<Option<Session>> {
        let sql = "SELECT owner, email, vouched, id FROM relay_sessions WHERE id = ?1";
        self.run(move |tx| tx.query_row(sql, [id], session).optional()).await
    }

    pub(crate) async fn end_session(&self, token_hash: String) -> Result<Option<i64>> {
        let sql = "DELETE FROM relay_sessions WHERE token_hash = ?1 RETURNING id";
        self.run(move |tx| tx.query_row(sql, [token_hash], |row| row.get(0)).optional()).await
    }

    /// Returns how many devices were signed in with this address.
    pub(crate) async fn end_sessions_of(&self, email: String) -> Result<usize> {
        self.run(move |tx| {
            tx.execute("DELETE FROM relay_sign_ins WHERE email = ?1 AND taken = 0", [&email])?;
            tx.execute("DELETE FROM relay_sessions WHERE email = ?1", [&email])
        })
        .await
    }

    /// Being connected counts as use. Returns which of the `open` sessions still exist.
    pub(crate) async fn tidy(&self, open: Vec<i64>, now: i64, unused_since: i64) -> Result<Vec<i64>> {
        self.run(move |tx| {
            let mut kept = Vec::with_capacity(open.len());
            {
                let mut used = tx.prepare("UPDATE relay_sessions SET used_at_ms = ?2 WHERE id = ?1")?;
                for id in open {
                    if used.execute([id, now])? == 1 {
                        kept.push(id);
                    }
                }
            }
            tx.execute("DELETE FROM relay_sessions WHERE used_at_ms < ?1", [unused_since])?;
            tx.execute("DELETE FROM relay_sign_ins WHERE ends_at_ms <= ?1", [now])?;
            Ok(kept)
        })
        .await
    }
}

fn person(row: &Row<'_>, first: usize) -> rusqlite::Result<Person> {
    Ok(Person { owner: row.get(first)?, email: row.get(first + 1)?, vouched: row.get(first + 2)? })
}

fn session(row: &Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session { person: person(row, 0)?, id: row.get(3)? })
}

fn open(path: &Path) -> anyhow::Result<(Connection, [u8; 32])> {
    let mut create = OpenOptions::new();
    create.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut create, 0o600);
    create.open(path)?;
    let mut connection = Connection::open(path)?;
    // The program that signs somebody out also writes.
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = transaction.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    ensure!(version <= VERSION, "it was made by a newer version");
    if version < VERSION {
        transaction.execute_batch(SCHEMA)?;
        transaction.pragma_update(None, "user_version", VERSION)?;
        let secret: [u8; 32] = random().map_err(|error| anyhow::anyhow!("{error}"))?;
        transaction.execute("INSERT INTO relay_secret (only_one, secret) VALUES (1, ?1)", [secret])?;
    }
    let secret = transaction.query_row("SELECT secret FROM relay_secret", [], |row| row.get(0))?;
    transaction.commit()?;
    Ok((connection, secret))
}

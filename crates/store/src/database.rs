use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use anyhow::{Context, ensure};
use huxflux_kernel::{Error, ErrorKind, Result, Service};
use huxflux_protocol::Event;
use rusqlite::{Connection, OpenFlags, config::DbConfig};
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::{
    clock::Clock,
    events::{self, Replay},
    migrations::{self, Migration},
    vault::Vault,
    writer::{self, Message, Tx},
};

/// Writers wait when this many jobs are queued.
const WRITE_QUEUE: usize = 1024;
/// A subscriber this many events behind is told so, and catches up with `events_after`.
const LIVE_EVENTS: usize = 4096;
const READERS: usize = 4;
/// More than the hub has.
const STATEMENTS: usize = 512;

#[derive(Clone)]
pub struct Store {
    queue: mpsc::Sender<Message>,
    published: broadcast::Sender<Arc<Event>>,
    readers: Arc<Readers>,
    pub clock: Clock,
}

/// Owns the writer. Must be running for `Store::write` to finish.
pub struct StoreService {
    connection: Connection,
    queue: mpsc::Receiver<Message>,
    /// Weak, so that this service does not keep its own queue open.
    stop: mpsc::WeakSender<Message>,
    published: broadcast::Sender<Arc<Event>>,
    clock: Clock,
}

struct Readers {
    path: PathBuf,
    vault: Arc<Vault>,
    permits: Semaphore,
    idle: Mutex<Vec<Connection>>,
}

impl Store {
    /// Opens or creates the database and applies `migrations`. Blocks, so call it before serving requests.
    pub fn open(path: &Path, migrations: &[Migration]) -> anyhow::Result<(Self, StoreService)> {
        Self::open_with_clock(path, migrations, Clock::default())
    }

    pub fn open_with_clock(
        path: &Path,
        migrations: &[Migration],
        clock: Clock,
    ) -> anyhow::Result<(Self, StoreService)> {
        let mut connection = writable(path)?;
        let vault = Vault::open(&connection, path)?;
        vault.help(&connection)?;
        migrations::run(&mut connection, migrations)?;
        leave_no_traces(&connection)?;
        // How to undo each small step. In files, that took more time than saving. Only now, as the work before
        // this can need as much memory as the database has.
        connection.pragma_update(None, "temp_store", "MEMORY")?;

        let (sender, queue) = mpsc::channel(WRITE_QUEUE);
        let (published, _) = broadcast::channel(LIVE_EVENTS);
        let service = StoreService {
            connection,
            queue,
            stop: sender.downgrade(),
            published: published.clone(),
            clock: clock.clone(),
        };
        let readers = Readers {
            path: path.to_owned(),
            vault,
            permits: Semaphore::new(READERS),
            idle: Mutex::default(),
        };
        Ok((Self { queue: sender, published, readers: Arc::new(readers), clock }, service))
    }

    /// Runs `work` in a transaction and returns once it is saved. An error undoes everything `work` did.
    pub async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (reply, result) = oneshot::channel();
        self.queue.send(Message::Job(writer::job(work, reply))).await.map_err(|_| stopping())?;
        result.await.map_err(|_| stopping())?
    }

    /// Runs `work` on a snapshot that later writes do not change.
    pub async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let _permit = self.readers.permits.acquire().await?;
        let readers = Arc::clone(&self.readers);
        tokio::task::spawn_blocking(move || {
            let mut connection = readers.take()?;
            let snapshot = connection.transaction()?;
            let result = work(&snapshot);
            snapshot.finish()?;
            readers.put_back(connection);
            result
        })
        .await?
    }

    pub async fn events_after(&self, seen: u64, limit: u32) -> Result<Replay> {
        self.read(move |connection| events::events_after(connection, seen, limit)).await
    }

    /// New events as they are saved. Subscribe first, then replay, to leave no gap.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Event>> {
        self.published.subscribe()
    }

    pub async fn prune_events(&self, before_ms: i64) -> Result<usize> {
        self.write(move |tx| events::prune(tx.connection(), before_ms)).await
    }
}

/// For when the key is lost: makes a new one. Each statement in `forget` removes what was encrypted with the old one.
pub fn forget_secrets(path: &Path, migrations: &[Migration], forget: &[&str]) -> anyhow::Result<()> {
    let mut connection = writable(path)?;
    let work = connection.transaction()?;
    let vault = Vault::begin_again(&work, path)?;
    for statement in forget {
        work.execute_batch(statement)?;
    }
    work.commit()?;
    vault.help(&connection)?;
    migrations::run(&mut connection, migrations)?;
    leave_no_traces(&connection)
}

/// Copies a database that nobody has open, for going back to it.
#[expect(clippy::disallowed_methods, reason = "it blocks anyway, and callers know")]
pub fn copy_database(path: &Path, to: &Path) -> anyhow::Result<()> {
    let connection = writable(path)?;
    // One file is left then, which can take the place of another in one step.
    let is_busy: bool = connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    ensure!(!is_busy, "{} is in use", path.display());
    connection.close().map_err(|(_, error)| error)?;
    std::fs::copy(path, to).with_context(|| format!("copy {} to {}", path.display(), to.display()))?;
    std::fs::File::open(to)?.sync_all()?;
    Ok(())
}

/// Puts a copy back, and can do that again if it was interrupted. Keeps the newer one if nothing changed its tables,
/// because what was saved since is only there.
#[expect(clippy::disallowed_methods, reason = "it blocks anyway, and callers know")]
pub fn go_back_to(copy: &Path, path: &Path) -> anyhow::Result<()> {
    if !copy.exists() {
        return Ok(());
    }
    if migrations::applied(path).is_ok_and(|new| migrations::applied(copy).is_ok_and(|old| old == new)) {
        return Ok(std::fs::remove_file(copy)?);
    }
    for kind in ["-wal", "-shm"] {
        let mut extra = path.as_os_str().to_owned();
        extra.push(kind);
        match std::fs::remove_file(extra) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(std::fs::rename(copy, path)?)
}

fn writable(path: &Path) -> anyhow::Result<Connection> {
    let connection = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    // Survives a crash of the machine, not only of the hub. Batching pays for it.
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    // Otherwise what was deleted, such as a key, stays readable in the file.
    connection.pragma_update(None, "secure_delete", true)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    keep_statements(&connection)?;
    Ok(connection)
}

/// Otherwise SQLite reads most statements again each time, which takes longer than running them.
fn keep_statements(connection: &Connection) -> rusqlite::Result<()> {
    connection.set_prepared_statement_cache_capacity(STATEMENTS);
    // Else a statement is planned again for each value if a partial index could fit some of them.
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
    Ok(())
}

/// Before secrets were encrypted, deleted ones could stay in unused parts of the file. The log has old pages as well.
fn leave_no_traces(connection: &Connection) -> anyhow::Result<()> {
    let is_clean: bool = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if !is_clean {
        match connection.execute_batch("VACUUM") {
            Ok(()) => connection.pragma_update(None, "user_version", true)?,
            // It needs as much free space as the database has. The next start tries again.
            Err(error) => tracing::warn!("old data stays in unused parts of the database: {error}"),
        }
    }
    connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(())
}

fn stopping() -> Error {
    Error::new(ErrorKind::Internal, "stopping", "The hub is stopping. Try again in a moment.")
}

impl Readers {
    fn take(&self) -> Result<Connection> {
        if let Some(connection) = self.idle.lock().unwrap_or_else(PoisonError::into_inner).pop() {
            return Ok(connection);
        }
        let connection = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        keep_statements(&connection)?;
        self.vault.help(&connection)?;
        Ok(connection)
    }

    fn put_back(&self, connection: Connection) {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner).push(connection);
    }
}

#[async_trait::async_trait]
impl Service for StoreService {
    fn name(&self) -> &'static str {
        "store"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let Self { connection, mut queue, stop: sender, published, clock } = *self;
        let mut writer =
            tokio::task::spawn_blocking(move || writer::run(&connection, &mut queue, &published, &clock));
        tokio::select! {
            result = &mut writer => return result?,
            () = stop.cancelled() => {}
        }
        if let Some(sender) = sender.upgrade() {
            // Fails only when the writer has already ended.
            sender.send(Message::Stop).await.ok();
        }
        writer.await?
    }
}

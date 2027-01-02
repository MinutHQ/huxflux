use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use anyhow::{Context, ensure};
use huxflux_kernel::{CommandId, SpoolId, WorkspaceId};
use huxflux_protocol::RunnerEvent;
use rusqlite::{Connection, OptionalExtension, Row, config::DbConfig, params, types::Type};

const MIGRATIONS: [&str; 3] = [
    include_str!("../migrations/0001_runner.sql"),
    include_str!("../migrations/0002_published.sql"),
    include_str!("../migrations/0003_browser.sql"),
];

/// About how much of what waits for the hub is in memory at once.
const MUCH_AT_ONCE: usize = 1024 * 1024;

#[derive(Clone)]
pub(crate) struct KnownWorkspace {
    pub(crate) system: String,
    pub(crate) folder: PathBuf,
    pub(crate) follows_changes: bool,
}

pub(crate) fn open(path: &Path) -> anyhow::Result<Connection> {
    let open = || format!("open {}. Is another runner using it?", path.display());
    let mut connection = Connection::open(path).with_context(open)?;
    // Two runners with one buffer would each do every command.
    connection.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    connection.pragma_update(None, "journal_mode", "WAL").with_context(open)?;
    // After a power failure the hub would otherwise know events that this machine has forgotten.
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    // How to undo each small step. In files, that took more time than saving.
    connection.pragma_update(None, "temp_store", "MEMORY")?;
    // Otherwise SQLite plans many statements again each time they get a value.
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
    let tx = connection.transaction()?;
    let version: usize = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    ensure!(version <= MIGRATIONS.len(), "{} was made by a newer version of Huxflux", path.display());
    for migration in MIGRATIONS.iter().skip(version) {
        tx.execute_batch(migration)?;
    }
    if version == 0 {
        tx.execute(
            "INSERT INTO runner_buffer (only_one, id) VALUES (1, ?1)",
            [SpoolId::generate().to_string()],
        )?;
    }
    tx.pragma_update(None, "user_version", MIGRATIONS.len())?;
    tx.commit()?;
    Ok(connection)
}

pub(crate) fn buffer_id(connection: &Connection) -> anyhow::Result<SpoolId> {
    let id: String = connection.query_row("SELECT id FROM runner_buffer", [], |row| row.get(0))?;
    Ok(id.parse()?)
}

/// The highest number ever given to an event, or 0.
pub(crate) fn newest_event(connection: &Connection) -> rusqlite::Result<u64> {
    let sql = "SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'runner_events'), 0)";
    connection.prepare_cached(sql)?.query_row([], |row| row.get(0))
}

pub(crate) fn size(connection: &Connection) -> rusqlite::Result<u64> {
    let sql = "SELECT coalesce(sum(length(data)), 0) FROM runner_events";
    connection.query_row(sql, [], |row| row.get(0))
}

pub(crate) fn add_event(
    connection: &Connection,
    kind: &str,
    command: Option<CommandId>,
    data: &str,
) -> rusqlite::Result<()> {
    let sql = "INSERT INTO runner_events (kind, command, data) VALUES (?1, ?2, ?3)";
    let command = command.map(|id| id.to_string());
    connection.prepare_cached(sql)?.execute(params![kind, command, data])?;
    Ok(())
}

/// Fewer than `limit` if they are large, but at least one.
pub(crate) fn events_after(
    connection: &Connection,
    seq: u64,
    limit: u32,
) -> rusqlite::Result<Vec<RunnerEvent>> {
    let sql = "SELECT seq, kind, command, data FROM runner_events WHERE seq > ?1 ORDER BY seq LIMIT ?2";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query(params![seq, limit])?;
    let (mut events, mut size) = (Vec::new(), 0);
    while size < MUCH_AT_ONCE
        && let Some(row) = rows.next()?
    {
        size += row.get_ref("data")?.as_str()?.len();
        events.push(event_row(row)?);
    }
    Ok(events)
}

fn event_row(row: &Row<'_>) -> rusqlite::Result<RunnerEvent> {
    let command: Option<String> = row.get("command")?;
    let data: String = row.get("data")?;
    Ok(RunnerEvent {
        seq: row.get("seq")?,
        kind: row.get("kind")?,
        command: command.map(|id| id.parse()).transpose().map_err(broken)?,
        data: serde_json::from_str(&data).map_err(broken)?,
    })
}

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

/// Returns the size of what was deleted.
pub(crate) fn delete_events(connection: &Connection, up_to: u64) -> rusqlite::Result<u64> {
    let sql = "DELETE FROM runner_events WHERE seq <= ?1 RETURNING length(data)";
    let mut statement = connection.prepare_cached(sql)?;
    let sizes = statement.query_map([up_to], |row| row.get::<_, u64>(0))?;
    sizes.sum()
}

pub(crate) fn has_answered(connection: &Connection, command: CommandId) -> rusqlite::Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM runner_events WHERE command = ?1)";
    connection.query_row(sql, [command.to_string()], |row| row.get(0))
}

pub(crate) fn save_workspace(
    connection: &Connection,
    id: WorkspaceId,
    known: &KnownWorkspace,
) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO runner_workspaces (id, system, folder) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET system = excluded.system, folder = excluded.folder",
        params![id.to_string(), known.system, known.folder.to_string_lossy()],
    )?;
    Ok(())
}

pub(crate) fn workspace(
    connection: &Connection,
    id: WorkspaceId,
) -> rusqlite::Result<Option<KnownWorkspace>> {
    let sql = "SELECT * FROM runner_workspaces WHERE id = ?1";
    connection.query_row(sql, [id.to_string()], workspace_row).optional()
}

fn workspace_row(row: &Row<'_>) -> rusqlite::Result<KnownWorkspace> {
    Ok(KnownWorkspace {
        system: row.get("system")?,
        folder: row.get::<_, String>("folder")?.into(),
        follows_changes: row.get("follows_changes")?,
    })
}

pub(crate) fn workspaces(connection: &Connection) -> rusqlite::Result<Vec<(WorkspaceId, KnownWorkspace)>> {
    let mut statement = connection.prepare("SELECT * FROM runner_workspaces")?;
    let read = |row: &Row<'_>| {
        let id: String = row.get("id")?;
        Ok((id.parse().map_err(broken)?, workspace_row(row)?))
    };
    statement.query_map([], read)?.collect()
}

/// `follows_changes` is changed only here.
pub(crate) fn save_follows_changes(
    connection: &Connection,
    id: WorkspaceId,
    follows: bool,
) -> rusqlite::Result<()> {
    let sql = "UPDATE runner_workspaces SET follows_changes = ?2 WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), follows])?;
    Ok(())
}

/// False if this was reported before, or the workspace is gone.
pub(crate) fn save_line(connection: &Connection, id: WorkspaceId, line: &str) -> rusqlite::Result<bool> {
    let sql = "UPDATE runner_workspaces SET line = ?2 WHERE id = ?1 AND line IS NOT ?2";
    Ok(connection.prepare_cached(sql)?.execute(params![id.to_string(), line])? > 0)
}

/// Like `save_line`. Without anything published, only a change is reported.
pub(crate) fn save_published(
    connection: &Connection,
    id: WorkspaceId,
    published: Option<&str>,
) -> rusqlite::Result<bool> {
    let sql = "UPDATE runner_workspaces SET published = ?2 WHERE id = ?1 AND published IS NOT ?2";
    Ok(connection.prepare_cached(sql)?.execute(params![id.to_string(), published])? > 0)
}

/// Like `save_line`.
pub(crate) fn save_browser(
    connection: &Connection,
    id: WorkspaceId,
    is_open: bool,
) -> rusqlite::Result<bool> {
    let sql = "UPDATE runner_workspaces SET browser = ?2 WHERE id = ?1 AND browser IS NOT ?2";
    Ok(connection.prepare_cached(sql)?.execute(params![id.to_string(), is_open])? > 0)
}

pub(crate) fn with_browser(connection: &Connection) -> rusqlite::Result<Vec<WorkspaceId>> {
    let mut statement = connection.prepare("SELECT id FROM runner_workspaces WHERE browser")?;
    let read = |row: &Row<'_>| row.get::<_, String>(0)?.parse().map_err(broken);
    statement.query_map([], read)?.collect()
}

pub(crate) fn extra_folders(connection: &Connection, id: WorkspaceId) -> rusqlite::Result<Vec<PathBuf>> {
    let sql = "SELECT folder FROM runner_extra_folders WHERE workspace = ?1 ORDER BY folder";
    let read = |row: &Row<'_>| Ok(PathBuf::from(row.get::<_, String>(0)?));
    connection.prepare_cached(sql)?.query_map([id.to_string()], read)?.collect()
}

/// Every folder whose work belongs to some workspace.
pub(crate) fn known_folders(connection: &Connection) -> rusqlite::Result<HashSet<PathBuf>> {
    let sql = "SELECT folder FROM runner_workspaces UNION SELECT folder FROM runner_extra_folders";
    let read = |row: &Row<'_>| Ok(PathBuf::from(row.get::<_, String>(0)?));
    connection.prepare_cached(sql)?.query_map([], read)?.collect()
}

pub(crate) fn add_extra_folder(
    connection: &Connection,
    id: WorkspaceId,
    folder: &Path,
) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO runner_extra_folders (folder, workspace) SELECT ?2, id FROM runner_workspaces
         WHERE id = ?1 ON CONFLICT DO NOTHING",
        params![id.to_string(), folder.to_string_lossy()],
    )?;
    Ok(())
}

pub(crate) fn forget_extra_folder(connection: &Connection, folder: &Path) -> rusqlite::Result<()> {
    let sql = "DELETE FROM runner_extra_folders WHERE folder = ?1";
    connection.execute(sql, [folder.to_string_lossy()])?;
    Ok(())
}

pub(crate) fn forget_workspace(connection: &Connection, id: WorkspaceId) -> rusqlite::Result<()> {
    connection.execute("DELETE FROM runner_workspaces WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

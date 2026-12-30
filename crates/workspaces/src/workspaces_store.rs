use std::str::FromStr;

use huxflux_kernel::{CommandId, MachineId, RepositoryId, Result, WorkspaceId};
use huxflux_protocol::{Change, Failure};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::de::DeserializeOwned;

use crate::{
    workspaces_changes::Reading,
    workspaces_merges::{Merge, MergeState},
    workspaces_model::{Publication, Repository, Workspace, WorkspaceState},
};

pub(crate) fn parsed<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(column)?;
    text.map(|text| text.parse())
        .transpose()
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))
}

pub(crate) fn required<T>(value: Option<T>, column: &str) -> rusqlite::Result<T> {
    value.ok_or_else(|| rusqlite::Error::InvalidColumnName(format!("{column} is missing or unknown")))
}

fn repository(row: &Row<'_>) -> rusqlite::Result<Repository> {
    Ok(Repository { id: required(parsed(row, "id")?, "id")?, name: row.get("name")?, url: row.get("url")? })
}

fn workspace_row(row: &Row<'_>) -> rusqlite::Result<Workspace> {
    let state: String = row.get("state")?;
    let state = WorkspaceState::ALL.into_iter().find(|known| known.as_str() == state);
    let (code, message): (Option<String>, Option<String>) =
        (row.get("failure_code")?, row.get("failure_message")?);
    Ok(Workspace {
        id: required(parsed(row, "id")?, "id")?,
        machine: required(parsed(row, "machine")?, "machine")?,
        repository: parsed(row, "repository")?,
        line: row.get("line")?,
        operation: row.get("operation")?,
        base: row.get("base")?,
        used_folder: row.get("used_folder")?,
        state: required(state, "state")?,
        folder: row.get("folder")?,
        failure: code.zip(message).map(|(code, message)| Failure { code, message }),
    })
}

pub(crate) fn repositories(connection: &Connection) -> Result<Vec<Repository>> {
    let mut statement =
        connection.prepare_cached("SELECT * FROM workspaces_repositories ORDER BY name, id")?;
    let repositories = statement.query_map([], repository)?.collect::<rusqlite::Result<_>>()?;
    Ok(repositories)
}

pub(crate) fn repository_by_id(connection: &Connection, id: RepositoryId) -> Result<Option<Repository>> {
    let found = connection
        .prepare_cached("SELECT * FROM workspaces_repositories WHERE id = ?1")?
        .query_row([id.to_string()], repository)
        .optional()?;
    Ok(found)
}

pub(crate) fn url_is_known(connection: &Connection, url: &str) -> Result<bool> {
    Ok(connection.prepare_cached("SELECT 1 FROM workspaces_repositories WHERE url = ?1")?.exists([url])?)
}

pub(crate) fn add_repository(connection: &Connection, repository: &Repository) -> Result<()> {
    connection.execute(
        "INSERT INTO workspaces_repositories (id, name, url) VALUES (?1, ?2, ?3)",
        params![repository.id.to_string(), repository.name, repository.url],
    )?;
    Ok(())
}

pub(crate) fn folder(
    connection: &Connection,
    repository: RepositoryId,
    machine: MachineId,
) -> Result<Option<String>> {
    let folder = connection
        .prepare_cached(
            "SELECT folder FROM workspaces_repository_folders WHERE repository = ?1 AND machine = ?2",
        )?
        .query_row([repository.to_string(), machine.to_string()], |row| row.get(0))
        .optional()?;
    Ok(folder)
}

pub(crate) fn save_folder(
    connection: &Connection,
    repository: RepositoryId,
    machine: MachineId,
    folder: &str,
) -> Result<()> {
    connection.execute(
        "INSERT INTO workspaces_repository_folders (repository, machine, folder) VALUES (?1, ?2, ?3)
         ON CONFLICT DO UPDATE SET folder = excluded.folder",
        [&repository.to_string(), &machine.to_string(), folder],
    )?;
    Ok(())
}

pub(crate) fn workspaces(connection: &Connection) -> Result<Vec<Workspace>> {
    let mut statement =
        connection.prepare_cached("SELECT * FROM workspaces WHERE state <> 'removed' ORDER BY id")?;
    let workspaces = statement.query_map([], workspace_row)?.collect::<rusqlite::Result<_>>()?;
    Ok(workspaces)
}

pub(crate) fn workspace(connection: &Connection, id: WorkspaceId) -> Result<Option<Workspace>> {
    let found = connection
        .prepare_cached("SELECT * FROM workspaces WHERE id = ?1")?
        .query_row([id.to_string()], workspace_row)
        .optional()?;
    Ok(found)
}

pub(crate) fn waiting_for(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<Workspace>> {
    let found = connection
        .prepare_cached("SELECT * FROM workspaces WHERE command = ?1 AND machine = ?2")?
        .query_row([command.to_string(), machine.to_string()], workspace_row)
        .optional()?;
    Ok(found)
}

/// With a number if another workspace of this repository is on that line, on any machine.
pub(crate) fn free_line(connection: &Connection, repository: RepositoryId, wanted: &str) -> Result<String> {
    let mut line = wanted.to_owned();
    let mut number = 1;
    while line_is_used(connection, repository, &line)? {
        number += 1;
        line = format!("{wanted}-{number}");
    }
    Ok(line)
}

/// False if it was named before.
pub(crate) fn name_line(connection: &Connection, id: WorkspaceId) -> Result<bool> {
    let sql = "UPDATE workspaces SET line_named = 1 WHERE id = ?1 AND line_named = 0";
    Ok(connection.execute(sql, [id.to_string()])? > 0)
}

fn line_is_used(connection: &Connection, repository: RepositoryId, line: &str) -> Result<bool> {
    let used = connection
        .prepare_cached(
            "SELECT 1 FROM workspaces WHERE repository = ?1 AND line = ?2 AND state <> 'removed'",
        )?
        .exists([&repository.to_string(), line])?;
    Ok(used)
}

pub(crate) fn folder_is_used(connection: &Connection, machine: MachineId, folder: &str) -> Result<bool> {
    let used = connection
        .prepare_cached(
            "SELECT 1 FROM workspaces WHERE machine = ?1 AND used_folder = ?2 AND state <> 'removed'",
        )?
        .exists([&machine.to_string(), folder])?;
    Ok(used)
}

/// Separate from `save`, because the workspace may still wait for the result of a command.
pub(crate) fn save_line(connection: &Connection, workspace: &Workspace) -> Result<()> {
    connection.execute(
        "UPDATE workspaces SET line = ?2, operation = ?3 WHERE id = ?1",
        params![workspace.id.to_string(), workspace.line, workspace.operation],
    )?;
    Ok(())
}

/// `command` is the one it now waits for. The line is kept as the machine reported it.
pub(crate) fn save(connection: &Connection, workspace: &Workspace, command: Option<CommandId>) -> Result<()> {
    let failure = workspace.failure.as_ref();
    connection.execute(
        "INSERT INTO workspaces
         (id, machine, repository, line, base, state, command, folder, failure_code, failure_message, used_folder)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (id) DO UPDATE SET state = excluded.state, command = excluded.command,
         folder = excluded.folder, failure_code = excluded.failure_code,
         failure_message = excluded.failure_message",
        params![
            workspace.id.to_string(),
            workspace.machine.to_string(),
            workspace.repository.map(|id| id.to_string()),
            workspace.line,
            workspace.base,
            workspace.state.as_str(),
            command.map(|id| id.to_string()),
            workspace.folder,
            failure.map(|failure| &failure.code),
            failure.map(|failure| &failure.message),
            workspace.used_folder,
        ],
    )?;
    Ok(())
}

/// False if it was known.
pub(crate) fn add_line(connection: &Connection, id: WorkspaceId, line: &str) -> Result<bool> {
    let sql = "INSERT INTO workspaces_lines (workspace, line) VALUES (?1, ?2) ON CONFLICT DO NOTHING";
    Ok(connection.prepare_cached(sql)?.execute([&id.to_string(), line])? > 0)
}

pub(crate) fn lines(connection: &Connection, id: WorkspaceId) -> Result<Vec<String>> {
    let sql = "SELECT line FROM workspaces_lines WHERE workspace = ?1 ORDER BY position";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_map([id.to_string()], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// False if it was known.
pub(crate) fn add_published(
    connection: &Connection,
    id: WorkspaceId,
    address: &str,
    line: Option<&str>,
    commit: &str,
    at_ms: i64,
) -> Result<bool> {
    let added = connection
        .prepare_cached(
            "INSERT INTO workspaces_published (workspace, address, line, revision, at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO NOTHING",
        )?
        .execute(params![id.to_string(), address, line.unwrap_or_default(), commit, at_ms])?;
    Ok(added > 0)
}

pub(crate) fn published(connection: &Connection, id: WorkspaceId) -> Result<Vec<Publication>> {
    let mut statement = connection.prepare_cached(
        "SELECT address, line, revision, at_ms FROM workspaces_published WHERE workspace = ?1
         ORDER BY address, line, position",
    )?;
    let mut rows = statement.query([id.to_string()])?;
    let mut all: Vec<Publication> = Vec::new();
    while let Some(row) = rows.next()? {
        let (address, line, at_ms): (String, String, i64) = (row.get(0)?, row.get(1)?, row.get(3)?);
        let line = (!line.is_empty()).then_some(line);
        let last = all.last_mut().filter(|last| last.address == address && last.line == line);
        if let Some(last) = last {
            last.commits.push(row.get(2)?);
            last.last_at_ms = at_ms;
        } else {
            let commits = vec![row.get(2)?];
            all.push(Publication { address, line, commits, first_at_ms: at_ms, last_at_ms: at_ms });
        }
    }
    Ok(all)
}

pub(crate) fn is_shown(connection: &Connection, id: WorkspaceId) -> Result<bool> {
    let sql = "SELECT 1 FROM workspaces WHERE id = ?1 AND shown = 1";
    Ok(connection.prepare_cached(sql)?.exists([id.to_string()])?)
}

pub(crate) fn save_shown(connection: &Connection, id: WorkspaceId, shown: bool) -> Result<()> {
    let sql = "UPDATE workspaces SET shown = ?2 WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), shown])?;
    Ok(())
}

pub(crate) fn shown(connection: &Connection) -> Result<Vec<WorkspaceId>> {
    let mut statement = connection.prepare("SELECT id FROM workspaces WHERE shown = 1")?;
    let ids = statement.query_map([], |row| required(parsed(row, "id")?, "id"))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn json<T: DeserializeOwned>(text: &str) -> rusqlite::Result<T> {
    serde_json::from_str(text)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))
}

pub(crate) fn changes(connection: &Connection, id: WorkspaceId) -> Result<Vec<Change>> {
    let sql = "SELECT change FROM workspaces_changes WHERE workspace = ?1 ORDER BY path";
    let mut statement = connection.prepare_cached(sql)?;
    let changes = statement.query_map([id.to_string()], |row| json(&row.get::<_, String>(0)?))?;
    Ok(changes.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn reading(connection: &Connection, id: WorkspaceId) -> Result<Reading> {
    let read = |row: &Row<'_>| {
        let failure =
            |column: &str| row.get::<_, Option<String>>(column)?.map(|text| json(&text)).transpose();
        Ok(Reading {
            read_at_ms: row.get("read_at_ms")?,
            left_out: row.get("left_out")?,
            failure: failure("failure")?,
            delayed: failure("delayed")?,
        })
    };
    let found = connection
        .prepare_cached("SELECT * FROM workspaces_change_reads WHERE workspace = ?1")?
        .query_row([id.to_string()], read)
        .optional()?;
    Ok(found.unwrap_or_default())
}

pub(crate) fn save_changes(
    connection: &Connection,
    id: WorkspaceId,
    files: &[Change],
    gone: &[String],
    reading: &Reading,
) -> Result<()> {
    let id = id.to_string();
    let mut remove =
        connection.prepare_cached("DELETE FROM workspaces_changes WHERE workspace = ?1 AND path = ?2")?;
    for path in gone {
        remove.execute([&id, path])?;
    }
    let mut save = connection.prepare_cached(
        "INSERT OR REPLACE INTO workspaces_changes (workspace, path, change) VALUES (?1, ?2, ?3)",
    )?;
    for change in files {
        save.execute([&id, &change.path, &serde_json::to_string(change)?])?;
    }
    let text = |failure: &Option<Failure>| failure.as_ref().map(serde_json::to_string).transpose();
    connection.execute(
        "INSERT OR REPLACE INTO workspaces_change_reads (workspace, read_at_ms, left_out, failure, delayed)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, reading.read_at_ms, reading.left_out, text(&reading.failure)?, text(&reading.delayed)?],
    )?;
    Ok(())
}

pub(crate) fn forget_changes(connection: &Connection, id: WorkspaceId) -> Result<()> {
    connection.execute("DELETE FROM workspaces_changes WHERE workspace = ?1", [id.to_string()])?;
    connection.execute("DELETE FROM workspaces_change_reads WHERE workspace = ?1", [id.to_string()])?;
    Ok(())
}

fn merge(row: &Row<'_>) -> rusqlite::Result<Merge> {
    let state: String = row.get("state")?;
    let state = MergeState::ALL.into_iter().find(|known| known.as_str() == state);
    Ok(Merge {
        id: required(parsed(row, "id")?, "id")?,
        workspace: required(parsed(row, "workspace")?, "workspace")?,
        into: row.get("into_line")?,
        work: row.get("work")?,
        state: required(state, "state")?,
        revision: row.get("revision")?,
        conflicts: json(&row.get::<_, String>("conflicts")?)?,
        failure: row.get::<_, Option<String>>("failure")?.map(|text| json(&text)).transpose()?,
        asked_by: row.get("asked_by")?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

pub(crate) fn merges(connection: &Connection, id: WorkspaceId) -> Result<Vec<Merge>> {
    let sql = "SELECT * FROM workspaces_merges WHERE workspace = ?1 ORDER BY created_at_ms DESC, id DESC";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_map([id.to_string()], merge)?.collect::<rusqlite::Result<_>>()?)
}

/// The one that waits for this command.
pub(crate) fn merge_by(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<Merge>> {
    let sql = "SELECT merges.* FROM workspaces_merges AS merges
        JOIN workspaces ON workspaces.id = merges.workspace AND workspaces.machine = ?1
        WHERE merges.command = ?2 AND merges.state = 'merging'";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_row([machine.to_string(), command.to_string()], merge).optional()?)
}

pub(crate) fn is_merging(connection: &Connection, id: WorkspaceId) -> Result<bool> {
    let sql = "SELECT 1 FROM workspaces_merges WHERE workspace = ?1 AND state = 'merging'";
    Ok(connection.prepare_cached(sql)?.exists([id.to_string()])?)
}

pub(crate) fn add_merge(connection: &Connection, merge: &Merge, command: CommandId) -> Result<()> {
    let sql = "INSERT INTO workspaces_merges
        (id, workspace, into_line, work, state, conflicts, asked_by, created_at_ms, command)
        VALUES (?1, ?2, ?3, ?4, ?5, '[]', ?6, ?7, ?8)";
    let Merge { id, workspace, into, work, state, asked_by, created_at_ms, .. } = merge;
    let (id, workspace, command) = (id.to_string(), workspace.to_string(), command.to_string());
    let values = params![id, workspace, into, work, state.as_str(), asked_by, created_at_ms, command];
    connection.execute(sql, values)?;
    Ok(())
}

pub(crate) fn save_merge(connection: &Connection, merge: &Merge) -> Result<()> {
    let sql =
        "UPDATE workspaces_merges SET work = ?2, state = ?3, revision = ?4, conflicts = ?5, failure = ?6
        WHERE id = ?1";
    let Merge { id, work, state, revision, conflicts, failure, .. } = merge;
    let failure = failure.as_ref().map(serde_json::to_string).transpose()?;
    let conflicts = serde_json::to_string(conflicts)?;
    connection.execute(sql, params![id.to_string(), work, state.as_str(), revision, conflicts, failure])?;
    Ok(())
}

use huxflux_kernel::{MachineId, RepositoryId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    workspaces_model::{Repository, RepositoryFolder},
    workspaces_store::{parsed, required},
};

/// Without its folders.
fn repository(row: &Row<'_>) -> rusqlite::Result<Repository> {
    Ok(Repository {
        id: required(parsed(row, "id")?, "id")?,
        name: row.get("name")?,
        url: row.get("url")?,
        base: row.get("base")?,
        folders: Vec::new(),
    })
}

pub(crate) fn repositories(connection: &Connection) -> Result<Vec<Repository>> {
    let mut statement = connection
        .prepare_cached("SELECT * FROM workspaces_repositories WHERE removed = 0 ORDER BY name, id")?;
    let mut all: Vec<Repository> = statement.query_map([], repository)?.collect::<rusqlite::Result<_>>()?;
    for one in &mut all {
        one.folders = folders(connection, one.id)?;
    }
    Ok(all)
}

pub(crate) fn repository_by_id(connection: &Connection, id: RepositoryId) -> Result<Option<Repository>> {
    let found = connection
        .prepare_cached("SELECT * FROM workspaces_repositories WHERE id = ?1")?
        .query_row([id.to_string()], repository)
        .optional()?;
    let Some(found) = found else { return Ok(None) };
    Ok(Some(Repository { folders: folders(connection, id)?, ..found }))
}

fn folders(connection: &Connection, id: RepositoryId) -> Result<Vec<RepositoryFolder>> {
    let sql =
        "SELECT machine, folder FROM workspaces_repository_folders WHERE repository = ?1 ORDER BY machine";
    let mut statement = connection.prepare_cached(sql)?;
    let found = statement.query_map([id.to_string()], |row| {
        Ok(RepositoryFolder {
            machine: required(parsed(row, "machine")?, "machine")?,
            folder: row.get("folder")?,
        })
    })?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn with_url(connection: &Connection, url: &str) -> Result<Option<Repository>> {
    let sql = "SELECT * FROM workspaces_repositories WHERE url = ?1";
    let Some(found) = connection.prepare_cached(sql)?.query_row([url], repository).optional()? else {
        return Ok(None);
    };
    Ok(Some(Repository { folders: folders(connection, found.id)?, ..found }))
}

pub(crate) fn is_removed(connection: &Connection, id: RepositoryId) -> Result<bool> {
    let sql = "SELECT 1 FROM workspaces_repositories WHERE id = ?1 AND removed = 1";
    Ok(connection.prepare_cached(sql)?.exists([id.to_string()])?)
}

/// False if that changes nothing.
pub(crate) fn set_removed(connection: &Connection, id: RepositoryId, is_removed: bool) -> Result<bool> {
    let sql = "UPDATE workspaces_repositories SET removed = ?2 WHERE id = ?1 AND removed <> ?2";
    Ok(connection.execute(sql, params![id.to_string(), is_removed])? > 0)
}

pub(crate) fn add_repository(connection: &Connection, repository: &Repository) -> Result<()> {
    connection.execute(
        "INSERT INTO workspaces_repositories (id, name, url, base) VALUES (?1, ?2, ?3, ?4)",
        params![repository.id.to_string(), repository.name, repository.url, repository.base],
    )?;
    Ok(())
}

pub(crate) fn save_repository(connection: &Connection, repository: &Repository) -> Result<()> {
    let Repository { id, name, url, base, .. } = repository;
    let sql = "UPDATE workspaces_repositories SET name = ?2, base = ?3, url = ?4 WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), name, base, url])?;
    Ok(())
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

pub(crate) fn run_script(connection: &Connection, id: RepositoryId) -> Result<Option<String>> {
    let sql = "SELECT run_script FROM workspaces_repositories WHERE id = ?1";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], |row| row.get(0)).optional()?.flatten())
}

pub(crate) fn save_run_script(connection: &Connection, id: RepositoryId, script: Option<&str>) -> Result<()> {
    let sql = "UPDATE workspaces_repositories SET run_script = ?2 WHERE id = ?1";
    connection.execute(sql, params![id.to_string(), script])?;
    Ok(())
}

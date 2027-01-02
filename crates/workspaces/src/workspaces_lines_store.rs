use huxflux_kernel::{MachineId, ProjectId, RepositoryId, Result};
use rusqlite::{Connection, OptionalExtension, Row};

use crate::{
    workspaces_model::ProjectLine,
    workspaces_store::{parsed, required},
};

fn row(row: &Row<'_>) -> rusqlite::Result<ProjectLine> {
    Ok(ProjectLine {
        repository: required(parsed(row, "repository")?, "repository")?,
        line: row.get("line")?,
        machine: parsed(row, "machine")?,
    })
}

pub(crate) fn lines(connection: &Connection, project: ProjectId) -> Result<Vec<ProjectLine>> {
    let sql = "SELECT * FROM workspaces_project_lines WHERE project = ?1 ORDER BY repository";
    let mut query = connection.prepare_cached(sql)?;
    Ok(query.query_map([project.to_string()], row)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn line(
    connection: &Connection,
    project: ProjectId,
    repository: RepositoryId,
) -> Result<Option<ProjectLine>> {
    let sql = "SELECT * FROM workspaces_project_lines WHERE project = ?1 AND repository = ?2";
    let ids = [project.to_string(), repository.to_string()];
    Ok(connection.prepare_cached(sql)?.query_row(ids, row).optional()?)
}

/// Keeps the line that there already is.
pub(crate) fn add_line(
    connection: &Connection,
    project: ProjectId,
    repository: RepositoryId,
    line: &str,
) -> Result<()> {
    connection.execute(
        "INSERT INTO workspaces_project_lines (project, repository, line) VALUES (?1, ?2, ?3)
         ON CONFLICT DO NOTHING",
        [&project.to_string(), &repository.to_string(), line],
    )?;
    Ok(())
}

pub(crate) fn save_machine(
    connection: &Connection,
    repository: RepositoryId,
    line: &str,
    machine: MachineId,
) -> Result<()> {
    connection.execute(
        "UPDATE workspaces_project_lines SET machine = ?3
         WHERE repository = ?1 AND line = ?2 AND machine IS NULL",
        [&repository.to_string(), line, &machine.to_string()],
    )?;
    Ok(())
}

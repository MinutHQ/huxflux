use huxflux_artifacts::NO_PROJECT;
use huxflux_commonartifacts::Space;
use huxflux_kernel::{Error, ProjectId, Result};
use huxflux_projects::{project, projects};
use rusqlite::Connection;

/// The user's projects, and one for everything that is in none.
pub(crate) fn spaces(connection: &Connection) -> Result<Vec<Space>> {
    let general = Space { id: NO_PROJECT.into(), name: "No project".into(), can_push: true };
    let all = projects(connection)?.into_iter();
    let all = all.map(|one| Space { id: one.id.to_string(), name: one.name, can_push: true });
    Ok(std::iter::once(general).chain(all).collect())
}

pub(crate) fn project_of(connection: &Connection, space: &str) -> Result<Option<ProjectId>> {
    if space == NO_PROJECT {
        return Ok(None);
    }
    let missing = || Error::not_found("space_not_found", "There is no such space.");
    let id = space.parse().map_err(|_| missing())?;
    Ok(Some(project(connection, id).map_err(|_| missing())?.id))
}

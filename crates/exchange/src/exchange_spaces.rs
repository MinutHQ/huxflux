use huxflux_artifacts::{NO_PROJECT, Visitor, space_not_found};
use huxflux_commonartifacts::{Right, Space};
use huxflux_kernel::{ProjectId, Result};
use huxflux_projects::{project, projects};
use rusqlite::Connection;

/// The user's projects, and one for everything that is in none. Another system only hears of those in its reach.
pub(crate) fn spaces(connection: &Connection, visitor: &Visitor) -> Result<Vec<Space>> {
    let key = visitor.key(connection)?;
    let can_push = key.as_ref().is_none_or(|key| key.can.has(Right::Write));
    let all = projects(connection)?.into_iter().map(|one| (Some(one.id), one.name));
    let all = std::iter::once((None, "No project".into())).chain(all);
    let all = all.filter(|(project, _)| key.as_ref().is_none_or(|key| key.reaches_project(*project)));
    let space = |(project, name): (Option<ProjectId>, String)| {
        let id = project.map_or_else(|| NO_PROJECT.into(), |project| project.to_string());
        Space { id, name, can_push }
    };
    Ok(all.map(space).collect())
}

/// One that doesn't exist and one out of reach look the same.
pub(crate) fn project_of(
    connection: &Connection,
    visitor: &Visitor,
    space: &str,
) -> Result<Option<ProjectId>> {
    let found = if space == NO_PROJECT {
        None
    } else {
        let id = space.parse().map_err(|_| space_not_found())?;
        Some(project(connection, id).map_err(|_| space_not_found())?.id)
    };
    match visitor.key(connection)? {
        Some(key) if !key.reaches_project(found) => Err(space_not_found()),
        _ => Ok(found),
    }
}

/// The same, for something new.
pub(crate) fn project_for(
    connection: &Connection,
    visitor: &Visitor,
    space: &str,
) -> Result<Option<ProjectId>> {
    let project = project_of(connection, visitor, space)?;
    visitor.check_new(connection, project)?;
    Ok(project)
}

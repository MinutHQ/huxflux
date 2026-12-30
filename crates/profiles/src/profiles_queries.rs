use huxflux_kernel::{Error, ProfileId, Result};
use huxflux_policy::{Scope, Subject};
use huxflux_protocol::{Isolation, Limits};
use rusqlite::Connection;

use crate::{
    profiles_model::{Access, AccessInfo, Profile, ProfileContent},
    profiles_standard::standard,
    profiles_store,
    profiles_words::meaning,
};

/// The built-in one first.
pub fn profiles(connection: &Connection) -> Result<Vec<Profile>> {
    let own = profiles_store::profiles(connection)?.into_iter().map(|(id, content)| (Some(id), content));
    let all = [(None, standard()?)].into_iter().chain(own);
    Ok(all
        .map(|(id, content)| {
            let meaning = meaning(&content.limits(Access::default().isolation));
            Profile { id, content, meaning }
        })
        .collect())
}

pub(crate) fn content(connection: &Connection, id: Option<ProfileId>) -> Result<ProfileContent> {
    let Some(id) = id else { return standard() };
    profiles_store::profile(connection, id)?
        .ok_or_else(|| Error::not_found("profile_not_found", "There is no such profile."))
}

pub(crate) fn limits(connection: &Connection, access: Access) -> Result<Limits> {
    if access.isolation == Isolation::AsYou {
        return Ok(Limits::as_you());
    }
    Ok(content(connection, access.profile)?.limits(access.isolation))
}

/// What applies to an agent: its own, or else that of its project, or else the default.
pub fn access_of(connection: &Connection, subject: Subject) -> Result<Access> {
    let scopes =
        [Some(Scope::Agent(subject.agent)), subject.project.map(Scope::Project), Some(Scope::Default)];
    for scope in scopes.into_iter().flatten() {
        if let Some(access) = profiles_store::access(connection, scope)? {
            return Ok(access);
        }
    }
    Ok(Access::default())
}

pub fn limits_of(connection: &Connection, subject: Subject) -> Result<Limits> {
    limits(connection, access_of(connection, subject)?)
}

/// `subject` is needed for an agent, because this doesn't know its project.
pub fn access_in(connection: &Connection, scope: Scope, subject: Option<Subject>) -> Result<AccessInfo> {
    let chosen = profiles_store::access(connection, scope)?;
    let applies = match (chosen, subject) {
        (Some(chosen), _) => chosen,
        (None, Some(subject)) => access_of(connection, subject)?,
        (None, None) => profiles_store::access(connection, Scope::Default)?.unwrap_or_default(),
    };
    Ok(AccessInfo { chosen, applies, meaning: meaning(&limits(connection, applies)?) })
}

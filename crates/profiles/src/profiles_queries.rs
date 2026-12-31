use huxflux_kernel::{CredentialId, Error, ProfileId, Result};
use huxflux_policy::{Scope, Subject};
use huxflux_protocol::{CredentialHeader, Isolation, Limits, UsedCredential};
use rusqlite::Connection;

use crate::{
    profiles_credentials_store,
    profiles_model::{Access, AccessInfo, Profile, ProfileContent, is_within},
    profiles_standard::standard,
    profiles_store,
    profiles_words::meaning,
};

/// The built-in one first.
pub fn profiles(connection: &Connection) -> Result<Vec<Profile>> {
    let own = profiles_store::profiles(connection)?.into_iter().map(|(id, content)| (Some(id), content));
    let all = [(None, standard()?)].into_iter().chain(own);
    all.map(|(id, content)| {
        let limits = content.limits(Access::default().isolation, used(connection, &content)?);
        Ok(Profile { id, content, meaning: meaning(&limits) })
    })
    .collect()
}

pub(crate) fn content(connection: &Connection, id: Option<ProfileId>) -> Result<ProfileContent> {
    let Some(id) = id else { return standard() };
    profiles_store::profile(connection, id)?
        .ok_or_else(|| Error::not_found("profile_not_found", "There is no such profile."))
}

pub(crate) fn limits(connection: &Connection, access: Access) -> Result<Limits> {
    let limits = if access.isolation == Isolation::AsYou {
        Limits::as_you()
    } else {
        let content = content(connection, access.profile)?;
        content.limits(access.isolation, used(connection, &content)?)
    };
    Ok(Limits { browser: access.browser, ..limits })
}

pub(crate) fn used(connection: &Connection, content: &ProfileContent) -> Result<Vec<UsedCredential>> {
    let used = |id: &CredentialId| profiles_credentials_store::used(connection, *id).transpose();
    content.credentials.iter().filter_map(used).collect()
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

/// What a sandbox with this profile can reach, whoever works in it. An error if the profile is gone.
pub fn limits_of_sandbox(
    connection: &Connection,
    profile: Option<ProfileId>,
    isolation: Isolation,
) -> Result<Limits> {
    limits(connection, Access { isolation, profile, browser: false })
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

/// The secret, ready to be sent. Only for the machine whose agent uses it.
pub fn credential_header(connection: &Connection, id: CredentialId) -> Result<CredentialHeader> {
    profiles_credentials_store::header(connection, id)
}

/// Whether an agent with these limits may work in a sandbox with those. Folders don't matter, because a sandbox has
/// none of the user's.
pub fn may_work_in(agent: &Limits, sandbox: &Limits) -> bool {
    let without_folders = Limits { read: Vec::new(), change: Vec::new(), ..sandbox.clone() };
    is_within(&without_folders, agent)
}

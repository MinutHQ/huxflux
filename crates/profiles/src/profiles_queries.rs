use huxflux_kernel::{CredentialId, Error, MachineId, ProfileId, Result};
use huxflux_policy::{Scope, Subject};
use huxflux_protocol::{AccessLevel, CredentialHeader, Limits, RunsIn, UsedCredential};
use huxflux_store::Tx;
use rusqlite::Connection;

use crate::{
    profiles_credentials::{Credential, CredentialUse, Used},
    profiles_credentials_store,
    profiles_given::GivenTo,
    profiles_model::{Access, AccessInfo, Profile, ProfileContent, add, excess},
    profiles_standard::standard,
    profiles_store,
    profiles_words::meaning,
};

/// The built-in one first.
pub fn profiles(connection: &Connection) -> Result<Vec<Profile>> {
    let own = profiles_store::profiles(connection)?.into_iter().map(|(id, content)| (Some(id), content));
    let all = [(None, standard()?)].into_iter().chain(own);
    all.map(|(id, content)| {
        let limits = content.limits(Access::default().runs_in, used(connection, &content)?);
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
    let limits = match access.level {
        AccessLevel::Full => Limits::full(access.runs_in),
        AccessLevel::Limited => {
            let content = content(connection, access.profile)?;
            content.limits(access.runs_in, used(connection, &content)?)
        }
    };
    Ok(Limits { browser: access.browser, ..limits })
}

pub(crate) fn used(connection: &Connection, content: &ProfileContent) -> Result<Vec<Used>> {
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

/// Also what the user gave it besides its profile.
pub fn limits_of(connection: &Connection, subject: Subject) -> Result<Limits> {
    let limits = limits(connection, access_of(connection, subject)?)?;
    with_given(connection, limits, &those_of(subject))
}

/// The same on a machine. In a sandbox, it also has what all who work there have.
pub fn limits_on(connection: &Connection, subject: Subject, machine: MachineId) -> Result<Limits> {
    with_given_on(connection, machine, limits_of(connection, subject)?)
}

/// With what all who work in this sandbox were given.
pub fn with_given_on(connection: &Connection, machine: MachineId, limits: Limits) -> Result<Limits> {
    with_given(connection, limits, &[GivenTo::Machine(machine)])
}

/// The widest first. If two are for the same place, the last one counts.
fn those_of(subject: Subject) -> Vec<GivenTo> {
    let project = subject.project.map(GivenTo::Project);
    [Some(GivenTo::Everyone), project, Some(GivenTo::Agent(subject.agent))].into_iter().flatten().collect()
}

fn with_given(connection: &Connection, mut limits: Limits, to: &[GivenTo]) -> Result<Limits> {
    for to in to {
        for id in profiles_credentials_store::given(connection, *to)? {
            if let Some(used) = profiles_credentials_store::used(connection, id)? {
                add(&mut limits, used);
            }
        }
    }
    Ok(limits)
}

/// What a sandbox gets besides its profile. Has to be added outside of it.
pub fn given_on(connection: &Connection, machine: MachineId) -> Result<Vec<UsedCredential>> {
    let to = [GivenTo::Everyone, GivenTo::Machine(machine)];
    let limits = Limits { runs_in: RunsIn::LocalSandbox, ..Limits::default() };
    Ok(with_given(connection, limits, &to)?.credentials)
}

pub fn credential_uses(connection: &Connection) -> Result<Vec<CredentialUse>> {
    let profiles = profiles_store::profiles(connection)?;
    let all = profiles_credentials_store::credentials(connection)?.into_iter();
    all.map(|credential| {
        let id = credential.id;
        let has_it = |(_, profile): &&(ProfileId, ProfileContent)| profile.credentials.contains(&id);
        Ok(CredentialUse {
            profiles: profiles.iter().filter(has_it).map(|(id, _)| *id).collect(),
            given_to: profiles_credentials_store::given_to(connection, id)?,
            last_turn_at_ms: profiles_credentials_store::last_turn(connection, id)?,
            credential,
        })
    })
    .collect()
}

/// An agent starts a turn with these limits.
pub fn note_turn(tx: &Tx<'_>, limits: &Limits) -> Result<()> {
    let hidden = limits.credentials.iter().map(|used| used.id);
    for id in hidden.chain(limits.readable.iter().map(|secret| secret.id)) {
        profiles_credentials_store::note_turn(tx.connection(), id, tx.now().as_millisecond())?;
    }
    Ok(())
}

pub fn credential(connection: &Connection, id: CredentialId) -> Result<Credential> {
    profiles_credentials_store::credential(connection, id)
}

/// What a sandbox with this access can reach, whoever works in it. An error if its profile is gone.
pub fn limits_of_sandbox(connection: &Connection, access: Access) -> Result<Limits> {
    limits(connection, access)
}

/// What the user chose for an agent, without what it was given besides.
pub fn chosen_limits(connection: &Connection, subject: Subject) -> Result<Limits> {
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
    let to = match (scope, subject) {
        (_, Some(subject)) => those_of(subject),
        (Scope::Project(project), None) => vec![GivenTo::Everyone, GivenTo::Project(project)],
        _ => vec![GivenTo::Everyone],
    };
    let limits = with_given(connection, limits(connection, applies)?, &to)?;
    Ok(AccessInfo { chosen, applies, meaning: meaning(&limits) })
}

/// The secret, ready to be sent. Only for the machine whose agent uses it.
pub fn credential_header(connection: &Connection, id: CredentialId) -> Result<CredentialHeader> {
    profiles_credentials_store::header(connection, id)
}

/// Whether an agent with these limits may work in a sandbox with those. Full access is everything in the sandbox, whatever
/// that has.
pub fn may_work_in(agent: &Limits, sandbox: &Limits) -> bool {
    agent.level == AccessLevel::Full || excess(sandbox, agent).is_none()
}

/// Refuses a worker that could reach more than the agent that starts it. Both with what their places add.
pub fn check_reach(worker: &Limits, leader: &Limits, same_machine: bool) -> Result<()> {
    // Full access is to one machine, and says nothing about the user's others.
    let is_elsewhere = worker.is_unlimited() && !same_machine;
    let more = if is_elsewhere { Some("it would have full access to another machine") } else { None };
    more.or_else(|| excess(worker, leader)).map_or(Ok(()), |why| Err(more_access(why)))
}

pub(crate) fn more_access(why: &str) -> Error {
    let text = format!(
        "A worker can't get more access than the agent that starts it: {why}. The user can start this worker, or change \
         what one of you can access."
    );
    Error::denied("more_access", text)
}

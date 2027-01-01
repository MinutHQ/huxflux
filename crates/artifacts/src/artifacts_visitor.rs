use huxflux_access::{ArtifactKey, artifact_key};
use huxflux_commonartifacts::{
    Actor, Agent, Audience, By, Party, Person, Right, Rights, hears_of_deletion, person_here,
};
use huxflux_files::Who;
use huxflux_kernel::{ArtifactId, ArtifactKeyId, Error, ProjectId, Result};
use huxflux_policy::Subject;
use rusqlite::Connection;

use crate::{
    artifacts_access::{allowed_by_homes, rights},
    artifacts_model::{Artifact, Origin, artifact_not_found},
    artifacts_sharing_store, artifacts_store,
    artifacts_worker::worker_rights,
};

/// The only one that a hub has. Its ID in an artifact is made from this.
pub(crate) const USER: &str = "user";
const NO_NAME: &str = "The user";

/// Who asks over the protocol: the user, or one of their agents in another system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visitor {
    /// The key of the other system. An app of this hub has none, and gets everything that the user has.
    pub system: Option<ArtifactKeyId>,
    /// The name is what the other system says.
    pub agent: Option<Agent>,
    /// For an agent of this hub, which reaches what it reaches with its tools.
    pub worker: Option<Subject>,
}

/// What someone may do, as the rules of the protocol need it.
#[derive(Clone, Debug)]
pub(crate) struct Allowed {
    pub(crate) rights: Rights,
    is_agent: bool,
    /// What the key is for. It counts too for what someone may do without a right in this artifact.
    key: Rights,
}

impl Allowed {
    pub(crate) fn actor(&self) -> Actor<'_> {
        Actor { person: USER, is_agent: self.is_agent, rights: &self.rights }
    }

    pub(crate) fn needs(&self, right: Right) -> Result<()> {
        if self.rights.has(right) { Ok(()) } else { Err(not_allowed()) }
    }

    /// For changing what one has written oneself.
    pub(crate) fn key_lets(&self, right: Right) -> bool {
        self.key.has(right)
    }
}

pub(crate) fn not_allowed() -> Error {
    Error::denied("not_allowed", "The artifact or the key doesn't allow this.")
}

fn deleted() -> Error {
    Error::not_found("artifact_deleted", "This artifact was deleted.")
}

pub fn space_not_found() -> Error {
    Error::not_found("space_not_found", "There is no such space.")
}

impl Visitor {
    /// Without a system, such as for this hub itself.
    pub const USER: Self = Self { system: None, agent: None, worker: None };

    pub fn is_agent(&self) -> bool {
        self.agent.is_some()
    }

    /// As whom they send and find files.
    pub fn who(&self) -> Who {
        match self.system {
            Some(key) => Who::System { key, is_agent: self.is_agent() },
            None if self.is_agent() => Who::AgentsElsewhere,
            None => Who::User,
        }
    }

    /// What the user lets the other system do now. `None` means everything.
    pub fn key(&self, connection: &Connection) -> Result<Option<ArtifactKey>> {
        self.system.map(|id| artifact_key(connection, id)).transpose()
    }

    /// First what the user may do, then what their agents may. Outside of the key's reach, that is nothing.
    pub(crate) fn both(&self, key: Option<&ArtifactKey>, artifact: &Artifact) -> (Rights, Rights) {
        if key.is_some_and(|key| !key.reaches(artifact.id, artifact.project)) {
            return <(Rights, Rights)>::default();
        }
        let most = key.map_or_else(Rights::all, |key| key.can.clone());
        let of = |audience| rights(audience, self.system, artifact).and(&most).usable();
        (of(Audience::Person), of(Audience::Agent))
    }

    fn allowed(&self, key: Option<&ArtifactKey>, artifact: &Artifact) -> Allowed {
        let (person, agents) = self.both(key, artifact);
        let rights = if self.is_agent() { agents } else { person };
        let key = key.map_or_else(Rights::all, |key| key.can.clone());
        Allowed { rights, is_agent: self.is_agent(), key }
    }

    /// An artifact whose home is this hub, if this visitor may read it. A copy of another one doesn't exist here.
    pub(crate) fn find(&self, connection: &Connection, id: ArtifactId) -> Result<(Artifact, Allowed)> {
        if let Some(subject) = self.worker {
            let (artifact, rights) = worker_rights(connection, subject, id)?;
            let rights = rights.and(&allowed_by_homes(&artifact));
            let allowed = Allowed { key: rights.clone(), rights, is_agent: true };
            if artifact.origin == Origin::Elsewhere || !allowed.rights.has(Right::Read) {
                return Err(artifact_not_found());
            }
            return Ok((artifact, allowed));
        }
        let key = self.key(connection)?;
        let Some(artifact) = artifacts_store::artifact(connection, id)? else {
            let hears = artifacts_sharing_store::deleted(connection, id)?.is_some_and(|deleted| {
                let user = Party { person: USER, is_agent: false };
                let agent = deleted.agents.then_some(Party { person: USER, is_agent: true });
                let asks = Party { person: USER, is_agent: self.is_agent() };
                let involved: Vec<_> = agent.into_iter().chain([user]).collect();
                key.is_none_or(|key| key.reaches(id, deleted.project)) && hears_of_deletion(asks, &involved)
            });
            return Err(if hears { deleted() } else { artifact_not_found() });
        };
        let allowed = self.allowed(key.as_ref(), &artifact);
        if artifact.origin == Origin::Elsewhere || !allowed.rights.has(Right::Read) {
            return Err(artifact_not_found());
        }
        Ok((artifact, allowed))
    }

    /// Whether they may put something new into this project, or into none. Others look as if they didn't exist.
    pub fn check_new(&self, connection: &Connection, project: Option<ProjectId>) -> Result<()> {
        match self.key(connection)? {
            Some(key) if !key.reaches_project(project) => Err(space_not_found()),
            Some(key) if !key.can.has(Right::Write) => Err(not_allowed()),
            _ => Ok(()),
        }
    }

    /// Whether they may send files for its next version.
    pub fn check_write(&self, connection: &Connection, id: ArtifactId) -> Result<()> {
        self.find(connection, id)?.1.needs(Right::Write)
    }

    pub(crate) fn by(&self, connection: &Connection, id: ArtifactId) -> Result<By> {
        Ok(By { person: Some(user_here(connection, id)?), agent: self.agent.clone() })
    }
}

/// What they may do with an artifact whose home is this hub.
pub fn rights_of(connection: &Connection, visitor: &Visitor, id: ArtifactId) -> Result<Rights> {
    Ok(visitor.find(connection, id)?.1.rights)
}

/// How others see the user in this artifact.
pub fn user_here(connection: &Connection, id: ArtifactId) -> Result<Person> {
    let secret = artifacts_sharing_store::secret(connection)?;
    let id = person_here(&secret, &id.to_string(), USER);
    Ok(Person { id, name: user_name(connection)?, avatar: None })
}

/// What the user chose for others to see.
pub fn user_name(connection: &Connection) -> Result<String> {
    let saved = artifacts_sharing_store::settings(connection)?.map(|settings| settings.name);
    Ok(saved.filter(|name| !name.is_empty()).unwrap_or_else(|| NO_NAME.into()))
}

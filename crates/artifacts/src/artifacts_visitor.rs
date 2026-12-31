use huxflux_commonartifacts::{Actor, Agent, Audience, By, Person, Right, Rights, person_here};
use huxflux_kernel::{ArtifactId, Error, Result};
use rusqlite::Connection;

use crate::{
    artifacts_access::rights,
    artifacts_model::{Artifact, Origin, artifact_not_found},
    artifacts_sharing_store, artifacts_store,
};

/// The only one that a hub has. Its ID in an artifact is made from this.
pub(crate) const USER: &str = "user";
const NO_NAME: &str = "The user";

/// Who asks over the protocol: the user, or one of their agents in another system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Visitor {
    User,
    /// The name is what the other system says.
    Agent(Agent),
}

/// What someone may do, as the rules of the protocol need it.
#[derive(Clone, Debug)]
pub(crate) struct Allowed {
    pub(crate) rights: Rights,
    is_agent: bool,
}

impl Allowed {
    pub(crate) fn actor(&self) -> Actor<'_> {
        Actor { person: USER, is_agent: self.is_agent, rights: &self.rights }
    }

    pub(crate) fn needs(&self, right: Right) -> Result<()> {
        if self.rights.has(right) { Ok(()) } else { Err(not_allowed()) }
    }
}

pub(crate) fn not_allowed() -> Error {
    Error::denied("not_allowed", "The artifact doesn't allow this.")
}

fn deleted() -> Error {
    Error::not_found("artifact_deleted", "This artifact was deleted.")
}

impl Visitor {
    pub(crate) fn audience(&self) -> Audience {
        match self {
            Self::User => Audience::Person,
            Self::Agent(_) => Audience::Agent,
        }
    }

    pub(crate) fn allowed(&self, artifact: &Artifact) -> Allowed {
        let audience = self.audience();
        Allowed { rights: rights(audience, artifact), is_agent: audience == Audience::Agent }
    }

    /// An artifact whose home is this hub, if this visitor may read it. A copy of another one doesn't exist here.
    pub(crate) fn find(&self, connection: &Connection, id: ArtifactId) -> Result<(Artifact, Allowed)> {
        let Some(artifact) = artifacts_store::artifact(connection, id)? else {
            let was_visible = match artifacts_sharing_store::deleted(connection, id)? {
                Some(agents) => *self == Self::User || agents,
                None => false,
            };
            return Err(if was_visible { deleted() } else { artifact_not_found() });
        };
        let allowed = self.allowed(&artifact);
        if artifact.origin == Origin::Elsewhere || !allowed.rights.has(Right::Read) {
            return Err(artifact_not_found());
        }
        Ok((artifact, allowed))
    }

    pub(crate) fn by(&self, connection: &Connection, id: ArtifactId) -> Result<By> {
        let agent = match self {
            Self::User => None,
            Self::Agent(agent) => Some(agent.clone()),
        };
        Ok(By { person: Some(user_here(connection, id)?), agent })
    }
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

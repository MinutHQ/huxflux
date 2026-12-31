use huxflux_commonartifacts::{By, Limits, Rights};
use huxflux_kernel::{ArtifactId, Error, ServerId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub(crate) fn server_not_found() -> Error {
    Error::not_found("server_not_found", "This server isn't connected.")
}

pub(crate) fn no_home() -> Error {
    Error::not_found("no_home", "This artifact has no home on another server.")
}

/// Another system that the user connected, where artifacts can live.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Server {
    pub id: ServerId,
    pub url: String,
    /// What it calls itself.
    pub name: String,
    /// The ID there of whom this hub acts for.
    #[serde(skip)]
    pub person: String,
    /// Show it, so that nobody connects the wrong account unnoticed.
    pub person_name: String,
    /// What it offers besides showing: `push`, `comments`, `data` and others.
    pub features: Vec<String>,
    pub limits: Limits,
    /// Without, the user has to connect it again.
    pub signed_in: bool,
    #[serde(skip)]
    pub(crate) api: String,
    pub created_at_ms: i64,
}

impl Server {
    pub(crate) fn needs(&self, feature: &str) -> Result<(), Error> {
        if self.features.iter().any(|known| known == feature) {
            return Ok(());
        }
        Err(Error::conflict("not_offered", format!("{} doesn't offer this.", self.name)))
    }
}

/// Which artifact there is which one here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) artifact: ArtifactId,
    pub(crate) server: ServerId,
    pub(crate) remote: String,
    /// The version there that this hub has last got or sent.
    pub(crate) synced: String,
}

/// An artifact at its home, as it is there now.
#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct AtHome {
    pub(crate) server: ServerId,
    pub(crate) server_name: String,
    pub(crate) features: Vec<String>,
    /// Where people open it there.
    pub(crate) url: Option<String>,
    /// What the user may do there.
    pub(crate) can: Rights,
    /// What the user's agents may do there.
    pub(crate) agents: Rights,
    /// The user's ID in this artifact, to know their own comments and records.
    pub(crate) me: Option<String>,
    /// The hash of the newest version there.
    pub(crate) current: String,
    pub(crate) updated_by: Option<By>,
    /// Someone published there since, and this hub has its own changes too. Get theirs, or push as a new artifact.
    pub(crate) has_diverged: bool,
}

/// Where a version goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub(crate) struct NewHome {
    pub(crate) server: ServerId,
    /// One of those that the server names.
    pub(crate) space: String,
    /// For the question to the user, when an agent wants this.
    #[serde(skip)]
    pub(crate) space_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_only_asked_for_what_it_offers() {
        let server = Server {
            id: ServerId::generate(),
            url: "https://a.example/".into(),
            name: "A".into(),
            person: "p ada".into(),
            person_name: "Ada".into(),
            features: vec!["push".into()],
            limits: Limits::default(),
            signed_in: true,
            api: "https://a.example/api".into(),
            created_at_ms: 0,
        };
        assert!(server.needs("push").is_ok());
        assert_eq!(server.needs("data").unwrap_err().code(), "not_offered");
        let shown = serde_json::to_string(&server).unwrap();
        assert!(!shown.contains("p ada") && !shown.contains("/api"), "an app doesn't need these: {shown}");
    }
}

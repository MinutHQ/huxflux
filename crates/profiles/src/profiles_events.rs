//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{CredentialId, ProfileId};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    profiles_credentials::CredentialContent,
    profiles_model::{Access, ProfileContent},
};

/// What happened with profiles and credentials. Never has a secret.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum ProfileEvent {
    /// There is a new profile.
    #[serde(rename = "profile.created")]
    ProfileCreated { id: ProfileId, content: ProfileContent },
    /// A profile has changed.
    #[serde(rename = "profile.changed")]
    ProfileChanged { id: ProfileId, content: ProfileContent },
    /// A profile is gone.
    #[serde(rename = "profile.removed")]
    ProfileRemoved { id: ProfileId },
    /// There is a new credential.
    #[serde(rename = "credential.created")]
    CredentialCreated { id: CredentialId, content: CredentialContent },
    /// A credential has changed.
    #[serde(rename = "credential.changed")]
    CredentialChanged { id: CredentialId, content: CredentialContent },
    /// A credential is gone.
    #[serde(rename = "credential.removed")]
    CredentialRemoved { id: CredentialId },
    /// This agent or project can use it.
    #[serde(rename = "credential.given")]
    CredentialGiven { id: CredentialId, who: String },
    /// This agent or project can't use it any more.
    #[serde(rename = "credential.taken_back")]
    CredentialTakenBack { id: CredentialId, who: String },
    /// Which profile counts. The scope is `default` or the ID of a project or an agent.
    #[serde(rename = "access.changed")]
    AccessChanged { scope: String, access: Option<Access> },
}

impl Happened for ProfileEvent {}

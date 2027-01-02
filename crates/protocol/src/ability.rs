use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What a way to make sandboxes can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = SandboxAbility)]
pub enum Ability {
    /// It can open chosen places on the network and nothing else.
    ChosenHosts,
    /// It can open a single port of a place.
    ChosenPorts,
    /// It can add credentials to requests outside the sandbox.
    HiddenCredentials,
    /// The files are still there after it was stopped.
    KeptFiles,
    /// Signing in to a coding agent in one of them is enough for all.
    SharedLogins,
}

impl Ability {
    pub const ALL: [Self; 5] =
        [Self::ChosenHosts, Self::ChosenPorts, Self::HiddenCredentials, Self::KeptFiles, Self::SharedLogins];
}

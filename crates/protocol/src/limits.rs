//! What an agent's programs can reach on a machine.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{Host, ReadableSecret, UsedCredential};

/// What agents on this machine can be given. Sent after every connect.
pub const MACHINE_ACCESS: &str = "runner.access";

/// Where an agent works.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunsIn {
    /// A computer of the user, such as a laptop or a server.
    #[default]
    Machine,
    /// A container or a small virtual machine on the hub's computer.
    LocalSandbox,
    /// A machine at a cloud service.
    CloudSandbox,
}

/// How much an agent can access in the place where it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccessLevel {
    /// Its workspace, and what its profile allows.
    #[default]
    Limited,
    /// Everything in there. On a machine, that is what the user's account can. In a sandbox, it is the sandbox and the
    /// internet, and nothing of the user's computer.
    Full,
}

/// The default allows nothing, so a mistake can't open anything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub runs_in: RunsIn,
    pub level: AccessLevel,
    /// Folders and files besides the workspace. `~/` stands for the user's home folder on that machine.
    pub read: Vec<String>,
    pub change: Vec<String>,
    pub network: Network,
    #[serde(default)]
    pub credentials: Vec<UsedCredential>,
    /// Secrets that its programs read from a variable, so it can read them too. They have nothing to do with its limits.
    #[serde(default)]
    pub readable: Vec<ReadableSecret>,
    /// Whether it gets a browser on its machine. That one has the same network, and none of the credentials.
    #[serde(default)]
    pub browser: bool,
}

impl Limits {
    pub fn full(runs_in: RunsIn) -> Self {
        Self { runs_in, level: AccessLevel::Full, network: Network::Everything, ..Self::default() }
    }

    /// Whether nothing stands between it and the user's account. In a sandbox, something always does.
    pub fn is_unlimited(&self) -> bool {
        self.runs_in == RunsIn::Machine && self.level == AccessLevel::Full
    }
}

/// The harness's own service can always be reached, or it could not work.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    #[default]
    Nothing,
    Hosts(Vec<Host>),
    /// The internet. Places in the user's own network are still closed.
    Everything,
}

/// Content of `runner.access`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct KnownAccess {
    pub ways: Vec<AccessWay>,
}

/// One choice that a machine knows. What isn't listed doesn't exist there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AccessWay {
    pub runs_in: RunsIn,
    pub level: AccessLevel,
    /// Why it doesn't work there, and what to do about that. Missing if it works.
    pub problem: Option<String>,
}

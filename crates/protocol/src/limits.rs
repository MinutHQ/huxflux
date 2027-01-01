//! What an agent's programs can reach on a machine.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{Host, ReadableSecret, UsedCredential};

/// Which ways to limit agents work on this machine. Sent after every connect.
pub const ISOLATION: &str = "runner.isolation";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Isolation {
    /// No limits. It can do everything that the user's account can.
    AsYou,
    /// A process on the user's machine that sees only what it is given.
    #[default]
    Restricted,
    /// A container or a small virtual machine on the user's machine.
    LocalSandbox,
    /// A machine at a cloud service.
    CloudSandbox,
}

/// The default allows nothing, so a mistake can't open anything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub isolation: Isolation,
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
    pub fn as_you() -> Self {
        Self { isolation: Isolation::AsYou, ..Self::default() }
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

/// Content of `runner.isolation`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct KnownIsolation {
    pub ways: Vec<IsolationWay>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct IsolationWay {
    pub isolation: Isolation,
    /// Why it doesn't work there, and what to do about that. Missing if it works.
    pub problem: Option<String>,
}

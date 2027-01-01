//! Another version of Huxflux for a machine.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A live question that begins an update, or says how far it is. Ask again until the machine is there with the version.
pub const UPDATE_MACHINE: &str = "update_machine";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateMachine {
    pub version: String,
    /// Missing if the machine has to find it by itself.
    #[serde(default)]
    pub release: Option<SignedRelease>,
    /// Not only wait for agents, but also until nothing runs that they or the user started.
    #[serde(default)]
    pub spare_programs: bool,
}

/// Exactly what was signed, so that each machine can check it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRelease {
    pub content: String,
    pub signature: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineUpdate {
    #[serde(default)]
    pub step: Option<UpdateStep>,
    /// Why it stays as it is, for the user.
    #[serde(default)]
    pub problem: Option<String>,
}

/// How far an update is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateStep {
    /// In bytes.
    Downloading { done: u64, size: u64 },
    /// Ready, and waits until nobody is disturbed.
    Waiting {
        /// How many work at the moment.
        agents: u32,
        /// How many programs still run that agents or terminals started.
        programs: u32,
    },
    /// Back in a few seconds.
    Starting,
}

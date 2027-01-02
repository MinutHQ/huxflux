//! Checking finished work with commands, on the machine that has it.

use huxflux_kernel::WorkspaceId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::Limits;

pub const RUN_GATES: &str = "run_gates";

/// Runs them in this order until one fails. Repeating it starts over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunGates {
    pub workspace: WorkspaceId,
    /// Can be empty, to learn only which revision is there.
    pub gates: Vec<CommandGate>,
    /// The ones of the agent whose work it is, because it could have changed what the commands run.
    #[serde(default)]
    pub limits: Limits,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CommandGate {
    pub name: String,
    /// For the shell of the machine. It passes if it ends with 0.
    pub command: String,
    /// It fails if it takes longer.
    #[serde(default = "ten_minutes")]
    pub seconds: u32,
}

const fn ten_minutes() -> u32 {
    600
}

/// The result of `run_gates`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatesDone {
    /// Exactly this work was checked. Missing if the workspace has no version control.
    pub revision: Option<String>,
    /// Why the results say nothing about a revision.
    pub unfit: Option<Unfit>,
    /// Of the ones that ran.
    pub results: Vec<GateResult>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unfit {
    /// Some work isn't saved, so nothing ran.
    Unsaved,
    /// The work changed while the gates ran.
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct GateResult {
    pub name: String,
    pub passed: bool,
    /// Missing if it was ended from outside, such as when it took too long.
    pub exit: Option<i32>,
    pub timed_out: bool,
    /// The end of what it wrote.
    pub output: String,
}

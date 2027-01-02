use huxflux_kernel::{TerminalId, WorkspaceId};
use serde::{Deserialize, Serialize};

use crate::Limits;

pub const RUN_SETUP: &str = "run_setup";

/// Makes a workspace usable, such as by installing what the code needs. Repeating it starts over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSetup {
    pub workspace: WorkspaceId,
    /// Where the user can watch it, and end it.
    pub terminal: TerminalId,
    /// For the shell of the machine.
    pub script: String,
    /// The ones of the agent, because the script runs code that an agent can have changed.
    pub limits: Limits,
}

/// The result of `run_setup`, also if the script failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupDone {
    /// Missing if it was ended from outside.
    pub exit: Option<i32>,
    /// The end of what it printed.
    pub output: String,
}

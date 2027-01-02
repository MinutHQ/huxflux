//! What runs on a machine because an agent or the user started it, as its system says.

use huxflux_kernel::{AgentId, TerminalId, WorkspaceId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Something started or ended there that is worth telling. It only means "ask again".
pub const WORKSPACE_PROCESSES: &str = "workspace.processes";

pub const LIST_PROCESSES: &str = "list_processes";
pub const STOP_PROCESS: &str = "stop_process";
pub const STOP_PROGRAMS: &str = "stop_programs";

/// Kept by the hub as an event, so it has no command in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceProcesses {
    pub workspace: WorkspaceId,
    /// How many run, without those that began a moment ago and don't listen.
    pub running: usize,
    /// Every port where one of them listens, by number.
    pub ports: Vec<OpenPort>,
    /// How many have run for an hour while their agent was idle.
    #[serde(default)]
    pub left_running: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
pub struct OpenPort {
    pub port: u16,
    pub reach: PortReach,
}

/// Who can connect to a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PortReach {
    /// Only what runs with the same limits, or in the same sandbox.
    Closed,
    /// Every program on this computer.
    ThisComputer,
    /// Other devices in its network too, unless a firewall stops them.
    Network,
}

/// Content of `list_processes`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListProcesses {
    /// Without one, those of all workspaces.
    pub workspace: Option<WorkspaceId>,
}

/// Once the turn of this agent has ended, stop everything in its workspace but what runs in an open terminal. Nothing
/// happens if the agent works again by then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopPrograms {
    pub workspace: WorkspaceId,
    pub agent: AgentId,
}

/// A program that runs, with everything that it started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct RunningProcess {
    /// Stays the same while it runs, and is never used again.
    pub id: String,
    pub workspace: WorkspaceId,
    pub started_by: StartedBy,
    /// The terminal or setup script that it runs in, while that is open.
    pub terminal: Option<TerminalId>,
    #[schema(example = "npm run dev")]
    pub name: String,
    /// What looks like a password or key is replaced by `•••`.
    pub command: String,
    pub started_at_ms: i64,
    /// In bytes, without what its processes share.
    pub memory: u64,
    /// How many processes it consists of.
    pub processes: usize,
    /// Where it listens, by number.
    pub ports: Vec<OpenPort>,
    /// Since when it runs while its agent is idle. Only for what an agent started.
    #[serde(default)]
    pub agent_idle_since_ms: Option<i64>,
    /// It has run for an hour or more while its agent was idle, which is worth a quiet notice. Nothing is stopped.
    #[serde(default)]
    pub left_running: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StartedBy {
    Agent,
    /// The user, in a terminal.
    Terminal,
    Setup,
}

/// Content of `stop_process`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopProcess {
    /// Has to be the one that it belongs to.
    pub workspace: WorkspaceId,
    pub process: String,
}

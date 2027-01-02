//! What a harness offers for the start of a message.

use huxflux_kernel::AgentId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The whole list, after a program started and when it changed.
pub const AGENT_COMMANDS: &str = "agent.commands";

/// Content of `agent.commands`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCommands {
    pub agent: AgentId,
    pub harness: String,
    pub commands: Vec<OfferedCommand>,
}

/// A command or skill of the harness. A message that is `/`, its name and any other text runs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct OfferedCommand {
    /// Without the slash.
    pub name: String,
    /// Can be empty.
    pub description: String,
    /// What to write after the name, if the harness says so.
    pub hint: Option<String>,
    /// Missing if the harness doesn't say.
    pub source: Option<CommandSource>,
    /// Whether it is a skill. Also `false` if nobody knows, such as for one that is a part of the harness.
    #[serde(default)]
    pub is_skill: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommandSource {
    /// From files in the repository.
    Repository,
    /// The user's own on that machine.
    User,
}

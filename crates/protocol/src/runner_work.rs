//! What commands and events contain.

use huxflux_kernel::{AgentId, EntryId, RepositoryId, RequestId, TurnId, WorkspaceId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

pub const PREPARE_WORKSPACE: &str = "prepare_workspace";
pub const REMOVE_WORKSPACE: &str = "remove_workspace";
pub const START_TURN: &str = "start_turn";
pub const SEND_INPUT: &str = "send_input";
pub const ANSWER: &str = "answer";
pub const STOP_TURN: &str = "stop_turn";

pub const TURN_ENTRY: &str = "turn.entry";
pub const TURN_ASKED: &str = "turn.asked";
pub const TURN_ENDED: &str = "turn.ended";
/// Must be the first event after the runner starts or connects.
pub const RUNNING: &str = "runner.running";

/// Content of a `command.failed` event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareWorkspace {
    pub workspace: WorkspaceId,
    /// Without one, the workspace is an empty folder.
    pub repository: Option<RepositorySource>,
    pub line: Option<String>,
    pub base: Option<String>,
    /// Work in the repository's folder on this machine instead of a new one. It has no `line` or `base`.
    pub direct: bool,
}

/// Has a `folder`, a `url` or both. An existing folder on the machine is preferred.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositorySource {
    pub id: RepositoryId,
    pub url: Option<String>,
    pub folder: Option<String>,
}

/// Content of `command.done` for `prepare_workspace`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacePrepared {
    pub folder: String,
}

/// Succeeds if there is nothing to remove. Fails if changes would be lost and `discard_changes` is false.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveWorkspace {
    pub workspace: WorkspaceId,
    pub discard_changes: bool,
}

/// Done once the harness has accepted the message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartTurn {
    pub turn: TurnId,
    pub agent: AgentId,
    pub harness: String,
    pub folder: String,
    /// The harness's own conversation to continue.
    pub session: Option<String>,
    pub message: Input,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    pub id: EntryId,
    pub text: String,
}

/// Content of `command.done` for `start_turn`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnStarted {
    pub session: Option<String>,
}

/// Fails if the turn has ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendInput {
    pub turn: TurnId,
    pub message: Input,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GiveAnswer {
    pub turn: TurnId,
    pub question: RequestId,
    pub answer: Value,
}

/// The turn ends with its own event. This fails if the turn is not running.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopTurn {
    pub turn: TurnId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnEntry {
    pub turn: TurnId,
    pub id: EntryId,
    pub kind: String,
    pub content: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnAsked {
    pub turn: TurnId,
    pub question: RequestId,
    pub content: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnEnded {
    pub turn: TurnId,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Finished,
    Stopped,
    Failed(Failure),
}

/// Content of `runner.running`: every turn that is running at this point in the event stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub turns: Vec<TurnId>,
}

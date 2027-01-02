//! What commands and events contain.

use std::collections::BTreeMap;

use huxflux_kernel::{Account, AgentId, EntryId, FileHash, RepositoryId, RequestId, TurnId, WorkspaceId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::{Limits, runner_saves::CopyFiles, runner_send::Restore};

pub const PREPARE_WORKSPACE: &str = "prepare_workspace";
pub const RENAME_LINE: &str = "rename_line";
pub const REMOVE_WORKSPACE: &str = "remove_workspace";
pub const START_TURN: &str = "start_turn";
pub const SEND_INPUT: &str = "send_input";
pub const ANSWER: &str = "answer";
pub const STOP_TURN: &str = "stop_turn";
pub const FETCH_FILE: &str = "fetch_file";

/// A question to a model that belongs to no agent.
pub const ASK: &str = "ask";

pub const TURN_ENTRY: &str = "turn.entry";
pub const TURN_TEXT: &str = "turn.text";
pub const TURN_ASKED: &str = "turn.asked";
pub const TURN_WITHDRAWN: &str = "turn.withdrawn";
pub const TURN_ENDED: &str = "turn.ended";
/// What a workspace is on now, such as a branch.
pub const WORKSPACE_LINE: &str = "workspace.line";
/// What was sent from a workspace to where others see it, such as by a push.
pub const WORKSPACE_PUBLISHED: &str = "workspace.published";
/// What an agent can be set to and what applies. Sent when its program starts, and after every change.
pub const AGENT_SETTINGS: &str = "agent.settings";
/// What the harness itself calls an agent's conversation.
pub const AGENT_TITLE: &str = "agent.title";
/// The hash of the token that an agent's program gets for the hub's tools. Sent before the program has it.
pub const AGENT_TOKEN: &str = "agent.token";
/// Sent after every connect, before anything that happens later.
pub const RUNNING: &str = "runner.running";
/// Which agents this machine has. Sent after every connect.
pub const HARNESSES: &str = "runner.harnesses";

const MAX_NAME: usize = 80;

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
    /// A new one. It gets a number if there already is one with this name.
    pub line: Option<String>,
    pub base: Option<String>,
    /// Begin with the work on this line, if it is still there. The work is compared with `base` all the same.
    #[serde(default)]
    pub from: Option<String>,
    /// Work in the repository's folder on this machine instead of a new one. It has no `line`, and `base` only says
    /// what the work is compared with.
    pub direct: bool,
    /// Start like another workspace on this machine was, instead of from `base`.
    #[serde(default)]
    pub copy: Option<CopyFiles>,
    /// Start with work from another machine. `line` is kept if that can't get in the way of the work of others.
    #[serde(default)]
    pub restore: Option<Restore>,
}

/// Give the line that was made for the workspace a better name. Nothing happens if others may know it already, or if
/// it was renamed. The `workspace.line` event tells the result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameLine {
    pub workspace: WorkspaceId,
    pub line: String,
}

/// Has a `folder`, a `url` or both. An existing folder on the machine is preferred.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositorySource {
    pub id: RepositoryId,
    pub url: Option<String>,
    pub folder: Option<String>,
    /// Start from what the machine has already, if that has the base. It is always fetched for earlier work.
    #[serde(default)]
    pub without_fetch: bool,
}

/// Content of `command.done` for `prepare_workspace`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacePrepared {
    pub folder: String,
}

/// Content of `workspace.line`. Sent before the workspace is ready, and after every change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceLine {
    pub workspace: WorkspaceId,
    pub line: Option<String>,
    /// Why the work is away from this line for a moment, in the version control system's own word.
    pub operation: Option<String>,
}

/// Content of `workspace.published`: everything the machine still knows of. The hub also keeps what was in earlier ones.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacePublished {
    pub workspace: WorkspaceId,
    /// The lines of other folders that the agent made for the same repository.
    pub other_lines: Vec<String>,
    pub published: Vec<Published>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    /// Without a password.
    pub address: String,
    /// Its name at that address.
    pub line: Option<String>,
    /// What the line pointed to each time, newest first.
    pub commits: Vec<String>,
}

/// Succeeds if there is nothing to remove. Fails if changes would be lost and `discard_changes` is false.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveWorkspace {
    pub workspace: WorkspaceId,
    pub discard_changes: bool,
}

/// Done once the harness is ready. If the message then can't be given to it, the turn ends as failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartTurn {
    pub turn: TurnId,
    pub agent: AgentId,
    pub harness: String,
    /// Which login of that harness it uses.
    #[serde(default)]
    pub account: Account,
    pub workspace: WorkspaceId,
    pub folder: String,
    /// The harness's own conversation to continue.
    pub session: Option<String>,
    /// Go on from this moment of that conversation, in a new one.
    #[serde(default)]
    pub fork_at: Option<String>,
    /// The harness hasn't seen the newest part of the conversation. Get it from `/v1/turns/{id}/handover` first.
    #[serde(default)]
    pub handover: bool,
    /// What the user chose, by the ID or category that the harness uses. The turn fails if one can't apply.
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    /// The names of the hub's tools for this agent. Without any, its program is not told about the hub.
    #[serde(default)]
    pub tools: Vec<String>,
    pub message: Input,
    /// What its programs can reach. If the machine can't enforce this, the turn fails.
    #[serde(default)]
    pub limits: Limits,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    pub id: EntryId,
    pub text: String,
    /// The machine downloads them from the hub.
    #[serde(default)]
    pub files: Vec<Attachment>,
    /// Run it as a command of the harness, or fail. Without this, the harness must not take it for one.
    #[serde(default)]
    pub command: bool,
}

/// A file in the hub's storage, with the name it has here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Attachment {
    pub hash: FileHash,
    pub name: String,
    pub size: u64,
    /// Set only for images that are safe to show.
    pub media_type: Option<String>,
    /// Of a picture, in pixels.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl Attachment {
    /// Of something that hasn't been looked at.
    pub fn new(hash: FileHash, name: impl Into<String>, size: u64) -> Self {
        Self { hash, name: name.into(), size, media_type: None, width: None, height: None }
    }

    /// Works in every system and needs no quoting in a shell. The hash keeps files with equal names apart.
    pub fn name_on_disk(&self) -> String {
        let safe = |c: char| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' };
        let name: Vec<char> = self.name.chars().map(safe).collect();
        // The end, because it tells the type.
        let name: String = name.iter().skip(name.len().saturating_sub(MAX_NAME)).collect();
        let hash: String = self.hash.to_string().chars().take(8).collect();
        format!("{hash}-{name}")
    }
}

/// Upload a file from a workspace to the hub. The result is an `Attachment`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchFile {
    pub workspace: WorkspaceId,
    /// From the workspace's folder, or absolute. It must be a file that belongs to the workspace.
    pub path: String,
}

/// Content of `command.done` for `start_turn`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnStarted {
    pub session: Option<String>,
}

/// Content of `agent.settings`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSettings {
    pub agent: AgentId,
    pub harness: String,
    /// As the harness lists them: the `configOptions` of ACP.
    pub settings: Value,
}

/// A conversation, or the newest part of it, for a harness that hasn't seen it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handover {
    /// What the agent reads.
    pub text: String,
    /// For a file that it can open: the same with everything its tools returned.
    pub log: String,
    /// What was attached to messages. The text calls each one by its name on disk.
    pub files: Vec<Attachment>,
}

/// Content of `agent.title`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTitle {
    pub agent: AgentId,
    pub title: String,
}

/// One question, without tools and in a conversation of its own that is not kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub harness: String,
    #[serde(default)]
    pub account: Account,
    /// In the harness's own words. By default, its small one.
    pub model: Option<String>,
    pub text: String,
    #[serde(default)]
    pub limits: Limits,
}

/// Content of `command.done` for `ask`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub text: String,
    /// What it used in all. Missing if the harness doesn't say.
    pub tokens: Option<u64>,
}

/// Content of `agent.token`. The token itself never leaves the machine except to call a tool.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentToken {
    pub agent: AgentId,
    pub hash: String,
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

/// An item for the transcript. One with a known ID replaces that one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TurnEntry {
    pub turn: TurnId,
    pub id: EntryId,
    /// `KnownEntry` has the kinds and what each has as `content`. Ignore those that you don't know.
    pub kind: String,
    pub content: Value,
}

/// More text at the end of the `text` in an item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TurnText {
    pub turn: TurnId,
    pub id: EntryId,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnAsked {
    pub turn: TurnId,
    pub question: RequestId,
    pub content: Value,
}

/// The agent no longer needs the answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnWithdrawn {
    pub turn: TurnId,
    pub question: RequestId,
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
    /// The user's plan with the harness is used up.
    UsageLimit {
        message: String,
        /// Missing if the harness didn't say.
        resets_at_ms: Option<i64>,
    },
}

/// Content of `runner.harnesses`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct KnownHarnesses {
    pub harnesses: Vec<KnownHarness>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct KnownHarness {
    pub name: String,
    pub title: String,
    pub installed: bool,
    /// Commands for the user to run in a terminal on that machine.
    pub install: Option<String>,
    pub sign_in: Option<String>,
    /// Whether it can have more than one account there.
    #[serde(default)]
    pub accounts: bool,
}

/// Content of `runner.running`: every turn that is running at this point in the event stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub turns: Vec<TurnId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_on_disk_is_safe_and_keeps_its_end() {
        let name = |name: &str| Attachment::new(FileHash::of(b""), name, 0).name_on_disk();
        assert_eq!(name("Plan v2.md"), "e3b0c442-Plan_v2.md");
        assert_eq!(name("../../$(x)`写真`.png"), "e3b0c442-.._..___x_____.png");
        assert_eq!(name(&format!("{}.png", "a".repeat(200))).len(), 9 + MAX_NAME);
        assert!(name(&"é".repeat(200)).is_ascii());
    }
}

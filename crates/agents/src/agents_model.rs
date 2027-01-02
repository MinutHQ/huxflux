use std::collections::BTreeMap;

use huxflux_kernel::{
    Account, AgentId, ConnectionId, EntryId, Error, FetchId, FileHash, MachineId, ProjectId, RepositoryId,
    RequestId, Result, TurnId, WorkspaceId,
};
use huxflux_profiles::Access;
use huxflux_protocol::{Attachment, Author, Failure, Tag};
use huxflux_workspaces::RepositoryName;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::{
    agents_activity::Activity,
    agents_commands::AsCommand,
    agents_doing::Doing,
    agents_in_use::InUse,
    agents_limits::Tokens,
    agents_naming::{NameSource, NamingUse},
    agents_offered::KnownSettings,
    agents_reading::Reading,
    agents_seat::Seat,
    agents_turn::TurnState,
    agents_usage::UsageLimit,
};

pub(crate) const MAX_FILES: usize = 20;
const MAX_FILE_NAME: usize = 255;

/// How the newest turn of an agent went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnResult {
    pub state: TurnState,
    pub failure: Option<Failure>,
    /// The agent whose message started it. Missing if it was the user or the hub.
    pub asked_by: Option<AgentId>,
    /// The last thing that the agent said.
    pub reply: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Agent {
    pub id: AgentId,
    pub name: String,
    pub name_source: NameSource,
    pub naming: NamingUse,
    pub harness: String,
    /// Its login, by the list of its machine.
    pub account: Account,
    /// What its next turn uses. Missing until its harness has started once, unless somebody chose it. Load the
    /// agent again after `agent.settings_changed`.
    pub model: Option<InUse>,
    /// How hard it thinks. Also missing if its model has nothing to choose.
    pub effort: Option<InUse>,
    pub machine: MachineId,
    pub workspace: WorkspaceId,
    /// Missing for a worker in an empty folder.
    pub repository: Option<RepositoryName>,
    /// Where its work is now, such as a branch. Missing while it is on none, or has no files yet. Follow
    /// `workspace.line_changed` to keep it up to date.
    pub line: Option<String>,
    /// Missing when the user or an outside agent started it.
    pub started_by: Option<AgentId>,
    /// The outside agent whose work this is, also if one of its agents started this one.
    pub connection: Option<ConnectionId>,
    /// Why its leader chose this harness, model or effort. Missing if it didn't, or if the user has changed it.
    pub chosen_because: Option<String>,
    pub activity: Activity,
    /// What it does now, for a list. Missing without a turn, or until it uses its first tool in it.
    pub doing: Option<Doing>,
    /// Set while one holds it up.
    pub usage_limit: Option<UsageLimit>,
    /// Messages that no turn has received yet.
    pub waiting_messages: u32,
    pub project: Option<ProjectId>,
    /// Whether it leads that project.
    pub leads: bool,
    /// What it used so far, as far as the harness says.
    pub tokens: Tokens,
    pub reading: Reading,
    /// When something last happened in the chat, or else when it was made. Sort lists by this. Missing for a chat that
    /// was quiet since an earlier version of the hub.
    pub active_at_ms: Option<i64>,
    /// Missing unless the user has put it away.
    pub archived_at_ms: Option<i64>,
    /// Missing unless it is pinned. Sort pinned ones by this.
    pub pinned_at_ms: Option<i64>,
    /// It is archived, and goes once its machine has removed the workspace.
    pub is_deleting: bool,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
pub struct NewAgent {
    /// Without one, it is named after its message, and gets a better name as the work goes on.
    #[schema(max_length = 100)]
    pub name: Option<String>,
    /// The first message. Without a name, there must be one.
    pub message: Option<NewMessage>,
    /// The user can leave it out. Then the chat gets the harness and settings of `/v1/new-chats`.
    #[serde(default)]
    pub harness: String,
    /// Without one, the default of its project, repository or machine, or for a leader the one that it uses itself.
    #[serde(default)]
    pub account: Option<Account>,
    pub machine: MachineId,
    /// Without one, the agent gets an empty folder.
    pub repository: Option<RepositoryId>,
    pub base: Option<String>,
    /// An agent always starts others in its own project.
    pub project: Option<ProjectId>,
    /// Work in the user's own folder instead of a new one. Only the user can choose this.
    #[serde(default)]
    pub direct: bool,
    /// Values for settings such as `model` or `mode`, by the ID or category that the harness uses. Leaders
    /// can choose only `model` and `thought_level`.
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    /// How it is limited. Without it, as its project or the default says. An agent can't give more than it has.
    #[serde(default)]
    pub access: Option<Access>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Settings {
    /// Every turn starts with these. The harness decides about the rest.
    pub chosen: BTreeMap<String, Value>,
    /// What there is to choose, as the harness lists it: the `configOptions` of the Agent Client Protocol.
    /// `currentValue` is what applies now. Missing if this isn't known yet.
    pub offered: Option<Value>,
    /// The agent hasn't started yet, so `offered` is from another agent with the same harness and machine.
    pub offered_to_another: bool,
    pub known: KnownSettings,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    #[default]
    NextTurn,
    /// Into the turn that is running. Without one, or if it ends first, the message starts the next turn.
    ThisTurn,
}

#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
pub struct NewMessage {
    /// `@src/main.rs`, or `@"with spaces.md"`, names something in the workspace. The agent gets its path and not its
    /// content. If it's gone by then, it stays as it was typed. The text can be empty if there are `files`.
    pub text: String,
    /// At most 20, uploaded before.
    #[serde(default)]
    pub files: Vec<NewAttachment>,
    #[serde(default)]
    pub delivery: Delivery,
    /// Who it is for, by default the worker. A bot can be tagged in a chat that it began, if it isn't muted. It gets
    /// this message but nothing else of the chat.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// By default, `if_known`. An app that shows a list and lets the user choose from it says `always`. A command always
    /// starts a turn of its own, also with `this_turn`.
    #[serde(default = "AsCommand::if_known")]
    pub command: AsCommand,
    /// Sending again with the same key does nothing. Over HTTP, `Idempotency-Key` does this for every command.
    #[serde(skip)]
    pub key: Option<String>,
    /// What the user asked a bot for. It is news in the chat, and not in "Needs you".
    #[serde(skip)]
    pub is_answer: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
pub struct NewAttachment {
    pub hash: FileHash,
    pub name: String,
}

/// A file from the agent's machine. It is still on its way if it has neither a `file` nor a `failure`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct AgentFile {
    pub id: FetchId,
    pub agent: AgentId,
    pub path: String,
    pub file: Option<Attachment>,
    pub failure: Option<Failure>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessageState {
    /// Not confirmed by the machine yet.
    Waiting,
    Delivered,
    Cancelled,
    /// Its turn failed before the agent received it.
    Failed,
}

impl MessageState {
    pub(crate) const ALL: [Self; 4] = [Self::Waiting, Self::Delivered, Self::Cancelled, Self::Failed];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Delivered => "delivered",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Message {
    pub id: EntryId,
    pub agent: AgentId,
    pub author: Author,
    /// Who it is for. Empty means the worker.
    pub tags: Vec<Tag>,
    /// The worker gets it only once the user lets the bot and the worker go on.
    pub held: bool,
    /// Set when the hub wrote this, to pass on your answer to that request. These are not the user's own words.
    pub approval: Option<RequestId>,
    /// Set if the hub wrote it to pass on news, such as `pull:pul_…` for a pull request.
    /// After `sender:`, it is the name of who wrote it in an earlier version.
    pub about: Option<String>,
    pub text: String,
    /// The text runs a command of the harness, such as `/review`.
    pub command: bool,
    pub files: Vec<Attachment>,
    pub state: MessageState,
    pub sent_at_ms: i64,
    /// The turn it is on its way to.
    pub turn: Option<TurnId>,
}

impl Message {
    /// These are the user's own words.
    pub(crate) const fn is_from_user(&self) -> bool {
        self.author.is_user()
    }
}

/// The newest turn of an agent, which tells how its work went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastTurn {
    pub agent: AgentId,
    pub turn: TurnId,
    pub state: TurnState,
    pub failure: Option<Failure>,
    /// The user has seen the failure, and leaves it as it is.
    pub dismissed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Question {
    pub id: RequestId,
    pub turn: TurnId,
    /// One of `KnownQuestion`. Its `kind` says which. Newer hubs can have more.
    pub content: Value,
    pub answer: Option<Value>,
}

/// One item in the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Entry {
    /// Load older entries with this.
    pub position: u64,
    /// It is new to the user if this is larger than `read_to` of the agent.
    pub seq: u64,
    pub id: EntryId,
    pub turn: TurnId,
    /// When it began. Missing for what an earlier version of the hub saved.
    pub at_ms: Option<i64>,
    /// When the tool was done, for a `tool_call` that has finished or failed.
    pub ended_at_ms: Option<i64>,
    /// `KnownEntry` has the kinds and what each has as `content`. Ignore those that you don't know.
    pub kind: String,
    pub content: Value,
}

/// One turn of a chat: the agent works until it is done, or needs a new message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChatTurn {
    pub id: TurnId,
    /// The message that began it.
    pub message: EntryId,
    pub state: TurnState,
    /// Why it failed.
    pub failure: Option<Failure>,
    /// The user has seen the failure, and leaves it as it is.
    pub dismissed: bool,
    /// With getting its folder ready. Missing if an earlier version saved it, or if it was copied from another chat.
    pub started_at_ms: Option<i64>,
    /// Missing while it goes on. The time in between includes waiting for the user.
    pub ended_at_ms: Option<i64>,
}

impl From<Turn> for ChatTurn {
    fn from(turn: Turn) -> Self {
        Self {
            id: turn.id,
            message: turn.message,
            state: turn.state,
            failure: turn.failure,
            dismissed: turn.dismissed,
            started_at_ms: turn.started_at_ms,
            ended_at_ms: turn.ended_at_ms,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AgentRecord {
    pub(crate) id: AgentId,
    pub(crate) name: String,
    pub(crate) name_source: NameSource,
    pub(crate) harness: String,
    pub(crate) account: Account,
    pub(crate) machine: MachineId,
    pub(crate) workspace: WorkspaceId,
    pub(crate) started_by: Option<AgentId>,
    pub(crate) connection: Option<ConnectionId>,
    pub(crate) settings: BTreeMap<String, Value>,
    pub(crate) chosen_because: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Turn {
    pub(crate) id: TurnId,
    pub(crate) agent: AgentId,
    pub(crate) message: EntryId,
    pub(crate) state: TurnState,
    /// The machine said that it started.
    pub(crate) confirmed: bool,
    /// Empty until it is sent to the machine.
    pub(crate) harness: String,
    pub(crate) account: Account,
    /// It starts with what the harness hasn't seen yet.
    pub(crate) handover: bool,
    pub(crate) failure: Option<Failure>,
    pub(crate) dismissed: bool,
    pub(crate) started_at_ms: Option<i64>,
    pub(crate) ended_at_ms: Option<i64>,
}

impl AgentRecord {
    pub(crate) fn seat(&self) -> Seat {
        Seat { harness: self.harness.clone(), account: self.account }
    }
}

impl Turn {
    pub(crate) fn seat(&self) -> Seat {
        Seat { harness: self.harness.clone(), account: self.account }
    }
}

pub(crate) fn agent_not_found() -> Error {
    Error::not_found("agent_not_found", "There is no such agent.")
}

pub(crate) fn check_content(text: &str, files: usize) -> Result<()> {
    if text.trim().is_empty() && files == 0 {
        return Err(Error::invalid("empty_message", "Write a message first."));
    }
    Ok(())
}

/// Only what no system could use as a name. The machine makes a safe one for its own folder.
pub(crate) fn check_file_name(name: &str) -> Result<&str> {
    let name = name.trim();
    let is_wrong = name.is_empty()
        || name.len() > MAX_FILE_NAME
        || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\'));
    if is_wrong {
        let text = format!("Give each file a name of at most {MAX_FILE_NAME} bytes, without folders.");
        return Err(Error::invalid("invalid_file_name", text));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_needs_text_or_a_file() {
        assert!(check_content(" \n", 0).is_err());
        assert!(check_content("", 1).is_ok());
        assert!(check_content("hi", 0).is_ok());
    }

    #[test]
    fn a_file_name_is_not_a_path() {
        assert_eq!(check_file_name(" 写真 1.png ").ok(), Some("写真 1.png"));
        for wrong in ["", " ", "a/b", "..\\b", "a\nb", &"x".repeat(256)] {
            assert!(check_file_name(wrong).is_err(), "{wrong:?}");
        }
    }
}

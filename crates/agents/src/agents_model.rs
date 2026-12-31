use std::collections::BTreeMap;

use huxflux_kernel::{
    AgentId, EntryId, Error, FetchId, FileHash, MachineId, ProjectId, RepositoryId, RequestId, Result,
    TurnId, WorkspaceId,
};
use huxflux_policy::Caller;
use huxflux_profiles::Access;
use huxflux_protocol::{Attachment, Failure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::{
    agents_limits::Tokens,
    agents_naming::{NameSource, NamingUse},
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

/// What an agent is doing. Clients show this and never work it out themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Idle,
    /// Waits for its workspace.
    Queued,
    Starting,
    Working,
    WaitingForUser,
    Stopping,
    /// Its harness has no usage left, and the user hasn't chosen what to do.
    UsageLimit,
    /// It continues by itself when the usage limit resets.
    WaitingForReset,
    /// Its machine is changing the files back to an earlier moment.
    GoingBack,
    /// It has a turn, but its machine isn't connected, so the turn may still be running.
    Unreachable,
}

pub(crate) fn activity(
    turn: Option<TurnState>,
    limit: Option<&UsageLimit>,
    is_moving: bool,
    connected: bool,
) -> Activity {
    match turn {
        None if is_moving => Activity::GoingBack,
        None if limit.is_some_and(|limit| limit.waiting) => Activity::WaitingForReset,
        None if limit.is_some() => Activity::UsageLimit,
        None | Some(TurnState::Finished | TurnState::Failed | TurnState::Stopped) => Activity::Idle,
        Some(_) if !connected => Activity::Unreachable,
        Some(TurnState::Queued) => Activity::Queued,
        Some(TurnState::Starting) => Activity::Starting,
        Some(TurnState::Working) => Activity::Working,
        Some(TurnState::WaitingForUser) => Activity::WaitingForUser,
        Some(TurnState::Stopping) => Activity::Stopping,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Agent {
    pub id: AgentId,
    pub name: String,
    pub name_source: NameSource,
    pub naming: NamingUse,
    pub harness: String,
    pub machine: MachineId,
    pub workspace: WorkspaceId,
    /// Missing when the user started it.
    pub started_by: Option<AgentId>,
    /// Why its leader chose this harness, model or effort. Missing if it didn't, or if the user has changed it.
    pub chosen_because: Option<String>,
    pub activity: Activity,
    /// Set while one holds it up.
    pub usage_limit: Option<UsageLimit>,
    /// Messages that no turn has received yet.
    pub waiting_messages: u32,
    pub project: Option<ProjectId>,
    /// Whether it leads that project.
    pub leads: bool,
    /// What it used so far, as far as the harness says.
    pub tokens: Tokens,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
pub struct NewAgent {
    /// Without one, it is named after its message, and gets a better name as the work goes on.
    pub name: Option<String>,
    /// The first message. Without a name, there must be one.
    pub message: Option<NewMessage>,
    pub harness: String,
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
    /// Can be empty if there are files.
    pub text: String,
    /// At most 20, uploaded before.
    #[serde(default)]
    pub files: Vec<NewAttachment>,
    #[serde(default)]
    pub delivery: Delivery,
    /// Sending again with the same key does nothing. Over HTTP, `Idempotency-Key` does this for every command.
    #[serde(skip)]
    pub key: Option<String>,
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
    /// Missing when it is from the user, or from the hub itself.
    pub author: Option<AgentId>,
    /// Set when the hub wrote this, to pass on your answer to that request. These are not the user's own words.
    pub approval: Option<RequestId>,
    /// Set if the hub wrote it to pass on news, such as `pull:pul_…` for a pull request.
    /// After `sender:`, it is the name of who wrote it in an earlier version.
    pub about: Option<String>,
    pub text: String,
    pub files: Vec<Attachment>,
    pub state: MessageState,
    pub sent_at_ms: i64,
    /// The turn it is on its way to.
    pub turn: Option<TurnId>,
}

/// The newest turn of an agent, which tells how its work went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastTurn {
    pub agent: AgentId,
    pub turn: TurnId,
    pub state: TurnState,
    pub failure: Option<Failure>,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Question {
    pub id: RequestId,
    pub turn: TurnId,
    pub content: Value,
    pub answer: Option<Value>,
}

/// One item in the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Entry {
    /// Load older entries with this.
    pub position: u64,
    pub id: EntryId,
    pub turn: TurnId,
    /// `message` for a message to the agent, or `copied` where the conversation of another agent ends, or one from
    /// an earlier version, which has no `from`. Other kinds come from the harness.
    pub kind: String,
    pub content: Value,
}

#[derive(Clone, Debug)]
pub(crate) struct AgentRecord {
    pub(crate) id: AgentId,
    pub(crate) name: String,
    pub(crate) name_source: NameSource,
    pub(crate) harness: String,
    pub(crate) machine: MachineId,
    pub(crate) workspace: WorkspaceId,
    pub(crate) started_by: Option<AgentId>,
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
    /// It starts with what the harness hasn't seen yet.
    pub(crate) handover: bool,
    pub(crate) failure: Option<Failure>,
}

/// An agent may talk to the agents it started or `leads`, and to the one that started it.
pub(crate) fn check_can_message(
    caller: Caller,
    agent: &AgentRecord,
    caller_started_by: Option<AgentId>,
    leads: bool,
) -> Result<()> {
    match caller {
        Caller::User => Ok(()),
        Caller::Agent(subject)
            if leads || agent.started_by == Some(subject.agent) || caller_started_by == Some(agent.id) =>
        {
            Ok(())
        }
        Caller::Agent(_) => Err(out_of_reach()),
    }
}

pub(crate) fn check_can_stop(caller: Caller, agent: &AgentRecord, leads: bool) -> Result<()> {
    match caller {
        Caller::User => Ok(()),
        Caller::Agent(subject) if leads || agent.started_by == Some(subject.agent) => Ok(()),
        Caller::Agent(_) => Err(out_of_reach()),
    }
}

/// The same as for an agent that doesn't exist, so that nothing is given away.
fn out_of_reach() -> Error {
    agent_not_found()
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
    use huxflux_policy::Subject;

    use super::*;

    #[test]
    fn an_agent_is_working_exactly_while_it_has_a_turn() {
        for state in TurnState::ALL {
            assert_eq!(
                activity(Some(state), None, false, true) == Activity::Idle,
                state.has_ended(),
                "{state:?}"
            );
            let offline = if state.has_ended() { Activity::Idle } else { Activity::Unreachable };
            assert_eq!(activity(Some(state), None, false, false), offline, "{state:?}");
        }
        assert_eq!(activity(None, None, false, false), Activity::Idle);
        assert_eq!(activity(None, None, true, true), Activity::GoingBack);
    }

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

    #[test]
    fn agents_reach_only_those_they_started_and_their_starter() {
        let record = |started_by| AgentRecord {
            id: AgentId::generate(),
            name: String::new(),
            name_source: NameSource::User,
            harness: String::new(),
            machine: MachineId::generate(),
            workspace: WorkspaceId::generate(),
            started_by,
            settings: BTreeMap::new(),
            chosen_because: None,
        };
        let caller = |agent: &AgentRecord| Caller::Agent(Subject { agent: agent.id, project: None });
        let parent = record(None);
        let (child, sibling) = (record(Some(parent.id)), record(Some(parent.id)));

        assert!(check_can_message(caller(&parent), &child, None, false).is_ok());
        assert!(check_can_message(caller(&child), &parent, child.started_by, false).is_ok());
        assert!(check_can_message(caller(&child), &sibling, child.started_by, false).is_err());
        assert!(check_can_message(caller(&child), &sibling, child.started_by, true).is_ok());
        assert!(check_can_stop(caller(&parent), &child, false).is_ok());
        assert!(check_can_stop(caller(&child), &parent, false).is_err());
        assert!(check_can_stop(caller(&child), &parent, true).is_ok());
        assert!(check_can_stop(Caller::User, &child, false).is_ok());
    }
}

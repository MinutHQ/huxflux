use std::collections::{BTreeMap, BTreeSet};

use huxflux_agents::Activity;
use huxflux_artifacts::kind_named;
use huxflux_kernel::{
    Account, AgentId, ChangeId, CommentId, Error, Link, MachineId, ProjectId, RepositoryId, Result, TaskId,
    WorkspaceId, check_name,
};
use huxflux_profiles::Access;
use huxflux_protocol::CommandGate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::{
    tasks_attention::Attention,
    tasks_checks::Check,
    tasks_choice::RepositoryChoice,
    tasks_state::{Stage, TaskState},
};

const MAX_TEXT: usize = 100_000;
const MAX_GATES: usize = 20;
const MAX_SECONDS: u32 = 2 * 60 * 60;

/// The name of the user's review, wherever a gate is named.
pub(crate) const REVIEW: &str = "review";

/// The user's answer about work that was checked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
pub struct Review {
    pub approve: bool,
    /// What has to be different. Needed unless you approve.
    pub comment: Option<String>,
    /// If you don't approve: what the worker showed is still right. Otherwise, it has to show something new.
    #[serde(default)]
    pub artifacts_are_fine: bool,
}

impl Review {
    pub fn approve() -> Self {
        Self { approve: true, ..Self::default() }
    }

    pub fn reject(comment: impl Into<String>) -> Self {
        Self { comment: Some(comment.into()), ..Self::default() }
    }
}

/// What must pass before a task is done. Without any, the user reviews the work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gate {
    /// Runs in the worker's folder, on its machine.
    Command(CommandGate),
    /// The worker has to show something, such as a picture of what it built.
    Artifact(ArtifactGate),
    /// The user looks at the work, after all commands have passed.
    Review,
}

/// Passes once the worker has published an artifact while it had the task. Add a review to have the user look at it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ArtifactGate {
    pub name: String,
    /// Such as `image`. Without it, any artifact will do.
    #[serde(default)]
    pub artifact_kind: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unblocker {
    Leader,
    User,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Blocked {
    pub reason: String,
    /// Who can let it go on.
    pub waits_for: Unblocker,
    /// `user`, `hub` or the agent that said so.
    pub by: String,
}

/// Everything about a task that can change. Its history is made of these fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Fields {
    pub(crate) title: String,
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) link: Option<String>,
    pub(crate) repository: Option<RepositoryId>,
    #[serde(default)]
    pub(crate) choice: Option<RepositoryChoice>,
    pub(crate) depends_on: BTreeSet<TaskId>,
    pub(crate) gates: Vec<Gate>,
    pub(crate) stage: Stage,
    pub(crate) worker: Option<AgentId>,
    pub(crate) blocked: Option<Blocked>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TaskRecord {
    pub(crate) id: TaskId,
    pub(crate) number: u32,
    pub(crate) project: Option<ProjectId>,
    pub(crate) created_by: String,
    pub(crate) created_at_ms: i64,
    pub(crate) fields: Fields,
}

#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
pub struct NewTask {
    #[schema(max_length = 100)]
    pub title: String,
    /// Everything the worker needs to know. It gets the title and this as its first message.
    #[serde(default)]
    pub text: String,
    /// Such as its ticket. Without one, the first link to a ticket in the title or text counts. Empty for none.
    pub link: Option<String>,
    pub project: Option<ProjectId>,
    /// Where a new worker for this task works. Without one, it gets an empty folder.
    pub repository: Option<RepositoryId>,
    /// Let the hub find the repository. See `repository_choice` of the task for what it found.
    #[serde(default)]
    pub choose_repository: bool,
    /// It is ready once these are done.
    #[serde(default)]
    pub depends_on: BTreeSet<TaskId>,
    /// Only the user can choose these, because they run outside the agent's reach.
    #[serde(default)]
    /// Without any, those of the project count. Without those too, the user reviews the work.
    pub gates: Vec<Gate>,
}

/// What is missing stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
pub struct TaskChange {
    #[schema(max_length = 100)]
    pub title: Option<String>,
    pub text: Option<String>,
    /// Empty to remove it.
    pub link: Option<String>,
    /// While a worker is on it, only the user can change it, and only before there are changes.
    pub repository: Option<RepositoryId>,
    /// Replaces the whole list.
    pub depends_on: Option<BTreeSet<TaskId>>,
    /// Replaces the whole list. A check that is running goes on with the old one.
    pub gates: Option<Vec<Gate>>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum Assignee {
    /// Starts a worker that is named after the task.
    New(NewWorker),
    Agent {
        agent: AgentId,
    },
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
pub struct NewWorker {
    pub harness: String,
    /// As when starting an agent.
    #[serde(default)]
    pub account: Option<Account>,
    pub machine: MachineId,
    /// Needed if the hub isn't sure. Otherwise the one of the task is used.
    pub repository: Option<RepositoryId>,
    /// Where its line starts, such as a branch.
    pub base: Option<String>,
    /// Values for the harness, as when starting an agent.
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    /// What it can reach, as when starting an agent.
    #[serde(default)]
    pub access: Option<Access>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Worker {
    pub agent: AgentId,
    pub name: String,
    /// From the agent, at this moment. Missing if the agent has no workspace or machine any more.
    pub activity: Option<Activity>,
    pub workspace: WorkspaceId,
    /// What it works on now, such as a branch.
    pub line: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Task {
    pub id: TaskId,
    /// Never used again for another task.
    pub number: u32,
    pub title: String,
    pub project: Option<ProjectId>,
    pub repository: Option<RepositoryId>,
    /// How it was chosen, or why it wasn't yet.
    pub repository_choice: Option<RepositoryChoice>,
    /// Its ticket or another page that it is about.
    pub link: Option<Link>,
    pub state: TaskState,
    pub blocked: Option<Blocked>,
    pub needs_attention: Option<Attention>,
    pub worker: Option<Worker>,
    pub depends_on: BTreeSet<TaskId>,
    /// Those that are not done yet.
    pub waits_for: BTreeSet<TaskId>,
    pub gates: Vec<Gate>,
    /// The newest one.
    pub check: Option<Check>,
    /// `user` or an agent.
    pub created_by: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = TaskComment)]
pub struct Comment {
    pub id: CommentId,
    /// `user`, `hub` or an agent. After `earlier:`, it is a name in the earlier version, and after `issue:`,
    /// someone wrote it in an issue tracker.
    pub author: String,
    pub text: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct TaskEdit {
    pub id: ChangeId,
    /// `user`, `hub` or an agent.
    pub by: String,
    /// Only the fields that changed. Empty for the creation of the task.
    #[schema(value_type = Object)]
    pub before: Map<String, Value>,
    #[schema(value_type = Object)]
    pub after: Map<String, Value>,
    pub can_undo: bool,
    pub at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct TaskDetails {
    #[serde(flatten)]
    pub task: Task,
    pub text: String,
    /// Oldest first.
    pub comments: Vec<Comment>,
    /// Oldest first.
    pub changes: Vec<TaskEdit>,
}

pub(crate) fn check_content(fields: Fields) -> Result<Fields> {
    let title = check_name(&fields.title)?.to_owned();
    if fields.text.len() > MAX_TEXT {
        return Err(Error::invalid("text_too_long", "This text is too long for a task."));
    }
    check_gates(&fields.gates)?;
    Ok(Fields { title, ..fields })
}

pub(crate) fn check_remark(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > MAX_TEXT {
        return Err(Error::invalid("invalid_text", "Write a text that isn't empty or very long."));
    }
    Ok(text.to_owned())
}

pub(crate) fn check_gates(gates: &[Gate]) -> Result<()> {
    let wrong = |text: &str| Err(Error::invalid("invalid_gate", text));
    let mut names = BTreeSet::new();
    for gate in gates {
        let name = match gate {
            Gate::Review => REVIEW,
            Gate::Command(CommandGate { name, .. }) | Gate::Artifact(ArtifactGate { name, .. })
                if name == REVIEW =>
            {
                return wrong("The name \"review\" is for the user's review.");
            }
            Gate::Command(CommandGate { name, command, seconds }) => {
                if check_name(name)? != name || command.trim().is_empty() {
                    return wrong("A gate needs a name and a command.");
                }
                if !(1..=MAX_SECONDS).contains(seconds) {
                    return wrong("A gate can take from one second to two hours.");
                }
                name
            }
            Gate::Artifact(ArtifactGate { name, artifact_kind }) => {
                if check_name(name)? != name {
                    return wrong("A gate needs a name.");
                }
                if artifact_kind.as_ref().is_some_and(|kind| kind_named(kind).is_err()) {
                    return wrong("There is no such kind of artifact.");
                }
                name
            }
        };
        if !names.insert(name) {
            return wrong("Every gate needs a name of its own.");
        }
    }
    if gates.len() > MAX_GATES {
        return wrong("These are too many gates.");
    }
    Ok(())
}

pub(crate) fn task_not_found() -> Error {
    Error::not_found("task_not_found", "There is no such task.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, seconds: u32) -> Gate {
        Gate::Command(CommandGate { name: name.into(), command: "make".into(), seconds })
    }

    fn shown(name: &str, kind: Option<&str>) -> Gate {
        Gate::Artifact(ArtifactGate { name: name.into(), artifact_kind: kind.map(Into::into) })
    }

    #[test]
    fn gates_have_names_of_their_own_and_an_end() {
        assert!(check_gates(&[command("tests", 1), Gate::Review, command("lint", 7200)]).is_ok());
        assert!(check_gates(&[shown("a page", Some("html")), shown("anything", None)]).is_ok());
        for wrong in [
            vec![command("tests", 1), command("tests", 2)],
            vec![Gate::Review, Gate::Review],
            vec![command("review", 1)],
            vec![shown("review", None)],
            vec![shown("", None)],
            vec![shown("a", Some("simulator"))],
            vec![shown("tests", None), command("tests", 1)],
            vec![command(" tests", 1)],
            vec![command("tests", 0)],
            vec![command("tests", 7201)],
            vec![Gate::Command(CommandGate { name: "x".into(), command: " ".into(), seconds: 1 })],
            (0..=MAX_GATES).map(|index| command(&index.to_string(), 1)).collect(),
        ] {
            assert!(check_gates(&wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn remarks_say_something() {
        assert_eq!(check_remark(" a ").ok().as_deref(), Some("a"));
        assert!(check_remark(" ").is_err() && check_remark(&"x".repeat(MAX_TEXT + 1)).is_err());
    }
}

use std::collections::BTreeMap;

use huxflux_agents::Tokens;
use huxflux_kernel::{
    AgentId, Error, MachineId, ProjectId, RepositoryId, Result, TaskId, WorkspaceId, check_name,
};
use huxflux_policy::Preset;
use huxflux_tasks::Gate;
use huxflux_workspaces::ProjectLine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

const MAX_GOAL: usize = 100_000;
const MAX_WORKERS: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectState {
    /// The user hasn't approved its limits yet, so only the leader works.
    Draft,
    Active,
    /// Turns that run go on to their end, and no new one starts.
    Paused,
    /// Nothing runs. Everything is kept, and it can be opened again.
    Closed,
}

impl ProjectState {
    pub(crate) const ALL: [Self; 4] = [Self::Draft, Self::Active, Self::Paused, Self::Closed];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Closed => "closed",
        }
    }

    pub(crate) const fn can_become(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Draft | Self::Paused | Self::Closed, Self::Active)
                | (Self::Active, Self::Paused)
                | (Self::Draft | Self::Active | Self::Paused, Self::Closed)
        )
    }

    /// Whether the leader can be woken.
    pub(crate) const fn is_open(self) -> bool {
        matches!(self, Self::Draft | Self::Active)
    }
}

/// What the leader wants. The user approves it, changes it or says no.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Proposal {
    pub name: String,
    pub goal: String,
    /// How many can work at once, besides the leader.
    pub workers: u32,
    /// How many the whole project may use, without those read from a prompt cache. Missing means no limit.
    pub tokens: Option<u64>,
}

/// Why the user should look at a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
// Tasks have a type of this name too, and the description of the API would mix them up.
#[schema(as = ProjectAttention)]
pub enum Attention {
    /// The leader waits for an answer to its proposal.
    Proposal,
    /// All tokens are used up, so nothing starts any more.
    TokensUsedUp,
    /// The leader's workspace or machine was removed. Choose another one.
    LeaderGone,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub goal: String,
    pub state: ProjectState,
    pub needs_attention: Option<Attention>,
    pub leader: AgentId,
    /// Everyone in it, also those that have ended.
    pub agents: Vec<AgentId>,
    /// Those that count towards the limit now.
    pub busy_workers: Vec<AgentId>,
    /// The most that can work at once, besides the leader. Missing until the user has approved it.
    pub workers: Option<u32>,
    /// The most that the project may use. Missing means no limit.
    pub tokens: Option<u64>,
    pub used: Tokens,
    /// The last one that was chosen. Single rules may have been changed since.
    pub preset: Option<Preset>,
    /// What tasks have to pass that have no gates of their own. Without any, you review each task.
    pub gates: Vec<Gate>,
    pub proposal: Option<Proposal>,
    pub proposed_at_ms: Option<i64>,
    /// Where finished work comes together, one per repository.
    pub lines: Vec<ProjectLine>,
    /// Those that aren't finished, and those that failed.
    pub merges: Vec<ProjectMerge>,
    /// `user` or an agent.
    pub created_by: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectMergeState {
    /// For its turn, or for the user's permission.
    Waiting,
    Merging,
    /// It conflicts, and goes back to its worker once there is room for it.
    Returning,
    Merged,
    NotMerged,
}

impl ProjectMergeState {
    pub(crate) const ALL: [Self; 5] =
        [Self::Waiting, Self::Merging, Self::Returning, Self::Merged, Self::NotMerged];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Merging => "merging",
            Self::Returning => "returning",
            Self::Merged => "merged",
            Self::NotMerged => "not_merged",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProjectMerge {
    /// Missing if it is the leader's own work.
    pub task: Option<TaskId>,
    pub workspace: WorkspaceId,
    pub repository: RepositoryId,
    pub revision: String,
    /// The line that gets the work.
    pub line: String,
    pub state: ProjectMergeState,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
pub struct NewProject {
    pub name: String,
    pub goal: String,
    pub leader: ProjectLeader,
    /// With this, it starts at once. Without it, the leader proposes the limits first.
    pub workers: Option<u32>,
    pub tokens: Option<u64>,
    /// What its agents may do. Without one, your default rules apply.
    pub preset: Option<Preset>,
    /// What every task has to pass, unless it has gates of its own. Without any, you review each task.
    #[serde(default)]
    pub gates: Vec<Gate>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum ProjectLeader {
    New(NewLeader),
    /// Keeps its conversation and workspace.
    Agent {
        agent: AgentId,
    },
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
pub struct NewLeader {
    pub harness: String,
    pub machine: MachineId,
    pub repository: Option<RepositoryId>,
    /// Where its line starts, such as a branch.
    pub base: Option<String>,
    /// Values for the harness, as when starting an agent.
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
}

/// What is missing stays as it is.
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
pub struct ProjectChange {
    pub name: Option<String>,
    pub goal: Option<String>,
    pub workers: Option<u32>,
    pub tokens: Option<u64>,
    /// Replaces all rules of the project.
    pub preset: Option<Preset>,
    /// For tasks without gates of their own.
    pub gates: Option<Vec<Gate>>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum ProposalAnswer {
    /// As proposed, except for what is given here.
    Approve(ProjectChange),
    /// Everything stays as it is. The leader gets the comment.
    Decline { comment: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectRecord {
    pub(crate) id: ProjectId,
    pub(crate) name: String,
    pub(crate) goal: String,
    pub(crate) state: ProjectState,
    pub(crate) leader: AgentId,
    pub(crate) workers: Option<u32>,
    pub(crate) tokens: Option<u64>,
    pub(crate) preset: Option<Preset>,
    pub(crate) proposal: Option<Proposal>,
    pub(crate) proposed_at_ms: Option<i64>,
    pub(crate) warned: Option<u64>,
    pub(crate) created_by: String,
    pub(crate) created_at_ms: i64,
}

impl ProjectRecord {
    pub(crate) fn changed(self, change: &ProjectChange) -> Self {
        Self {
            name: change.name.clone().unwrap_or(self.name),
            goal: change.goal.clone().unwrap_or(self.goal),
            workers: change.workers.or(self.workers),
            tokens: change.tokens.or(self.tokens),
            preset: change.preset.or(self.preset),
            ..self
        }
    }

    /// The limits in words, for the leader.
    pub(crate) fn limits(&self) -> String {
        limits(self.workers, self.tokens)
    }
}

pub(crate) fn limits(workers: Option<u32>, tokens: Option<u64>) -> String {
    let workers = match workers {
        None => "no workers yet".into(),
        Some(1) => "1 worker at once".into(),
        Some(workers) => format!("{workers} workers at once"),
    };
    match tokens {
        Some(tokens) => format!("{workers}, {tokens} tokens"),
        None => format!("{workers}, no limit for tokens"),
    }
}

pub(crate) fn check_content(record: ProjectRecord) -> Result<ProjectRecord> {
    check_limits(record.workers, record.tokens)?;
    Ok(ProjectRecord {
        name: check_name(&record.name)?.to_owned(),
        goal: check_goal(&record.goal)?,
        ..record
    })
}

pub(crate) fn check_proposal(proposal: &Proposal) -> Result<Proposal> {
    check_limits(Some(proposal.workers), proposal.tokens)?;
    let (name, goal) = (check_name(&proposal.name)?.to_owned(), check_goal(&proposal.goal)?);
    Ok(Proposal { name, goal, ..*proposal })
}

fn check_goal(goal: &str) -> Result<String> {
    let goal = goal.trim();
    if goal.is_empty() || goal.len() > MAX_GOAL {
        return Err(Error::invalid("invalid_goal", "Give the project a goal that isn't very long."));
    }
    Ok(goal.to_owned())
}

fn check_limits(workers: Option<u32>, tokens: Option<u64>) -> Result<()> {
    let fits = workers.is_none_or(|workers| (1..=MAX_WORKERS).contains(&workers));
    if fits && tokens.is_none_or(|tokens| tokens > 0 && i64::try_from(tokens).is_ok()) {
        return Ok(());
    }
    let text = format!("A project has 1 to {MAX_WORKERS} workers at once, and more than 0 tokens.");
    Err(Error::invalid("invalid_limits", text))
}

pub(crate) fn needs_attention(
    record: &ProjectRecord,
    used: Tokens,
    leader_is_active: bool,
) -> Option<Attention> {
    if record.state == ProjectState::Closed {
        None
    } else if !leader_is_active {
        Some(Attention::LeaderGone)
    } else if record.proposal.is_some() {
        Some(Attention::Proposal)
    } else if record.tokens.is_some_and(|most| used.new >= most) {
        Some(Attention::TokensUsedUp)
    } else {
        None
    }
}

/// While there is still enough left to finish something or ask for more.
pub(crate) fn runs_low(used: Tokens, most: u64) -> bool {
    used.new >= most / 5 * 4
}

pub(crate) fn project_not_found() -> Error {
    Error::not_found("project_not_found", "There is no such project.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> ProjectRecord {
        ProjectRecord {
            id: ProjectId::generate(),
            name: "Dark mode".into(),
            goal: "Everywhere".into(),
            state: ProjectState::Active,
            leader: AgentId::generate(),
            workers: Some(2),
            tokens: Some(100),
            preset: None,
            proposal: None,
            proposed_at_ms: None,
            warned: None,
            created_by: "user".into(),
            created_at_ms: 0,
        }
    }

    #[test]
    fn a_project_moves_only_as_planned() {
        use ProjectState::{Active, Closed, Draft, Paused};
        for (from, to) in [
            (Draft, vec![Active, Closed]),
            (Active, vec![Paused, Closed]),
            (Paused, vec![Active, Closed]),
            (Closed, vec![Active]),
        ] {
            let found: Vec<_> =
                ProjectState::ALL.into_iter().filter(|state| from.can_become(*state)).collect();
            assert_eq!(found, to, "{from:?}");
        }
    }

    #[test]
    fn a_project_says_what_it_needs_from_the_user() {
        let used = |new| Tokens { new, cached: 1000 };
        let proposal = Proposal { name: "x".into(), goal: "y".into(), workers: 1, tokens: None };
        let proposed = ProjectRecord { proposal: Some(proposal), ..record() };
        for (record, tokens, active, expected) in [
            (record(), 99, true, None),
            (record(), 100, true, Some(Attention::TokensUsedUp)),
            (proposed.clone(), 100, true, Some(Attention::Proposal)),
            (proposed.clone(), 0, false, Some(Attention::LeaderGone)),
            (ProjectRecord { state: ProjectState::Closed, ..proposed }, 100, false, None),
        ] {
            assert_eq!(needs_attention(&record, used(tokens), active), expected, "{record:?}");
        }
        assert!(!runs_low(used(79), 100) && runs_low(used(80), 100));
    }

    #[test]
    fn a_project_without_a_goal_or_with_senseless_limits_is_refused() {
        assert_eq!(check_content(ProjectRecord { goal: " a ".into(), ..record() }).unwrap().goal, "a");
        for (wrong, code) in [
            (ProjectRecord { goal: " ".into(), ..record() }, "invalid_goal"),
            (ProjectRecord { workers: Some(0), ..record() }, "invalid_limits"),
            (ProjectRecord { workers: Some(101), ..record() }, "invalid_limits"),
            (ProjectRecord { tokens: Some(0), ..record() }, "invalid_limits"),
            (ProjectRecord { tokens: Some(u64::MAX), ..record() }, "invalid_limits"),
        ] {
            assert_eq!(check_content(wrong).unwrap_err().code(), code);
        }
        assert!(check_content(ProjectRecord { workers: None, tokens: None, ..record() }).is_ok());
    }

    #[test]
    fn a_change_leaves_the_rest_as_it_is() {
        let change = ProjectChange { workers: Some(5), ..ProjectChange::default() };
        let before = record();
        assert_eq!(before.clone().changed(&change), ProjectRecord { workers: Some(5), ..before });
        assert_eq!(limits(Some(1), None), "1 worker at once, no limit for tokens");
        assert_eq!(limits(Some(2), Some(9)), "2 workers at once, 9 tokens");
    }
}

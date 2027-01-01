//! What the agents of a project may use together. Checked where they start, so nothing gets around it.

use huxflux_kernel::{AgentId, Error, ProjectId, Result};
use huxflux_tools::{Role, members, role};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    agents_archive_store::is_archived, agents_connections::is_out_of_tokens, agents_limits_store,
    agents_queries::is_active, agents_store, agents_usage_store,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// How many can work at once, besides the leader.
    pub workers: Option<u32>,
    /// Without those read from the prompt cache.
    pub tokens: Option<u64>,
    /// No new turn starts. What runs already goes on to its end.
    pub paused: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Tokens {
    /// Without those read from the prompt cache.
    pub new: u64,
    pub cached: u64,
}

impl Limits {
    pub(crate) fn hold(self, used: Tokens) -> bool {
        self.paused || self.tokens.is_some_and(|most| used.new >= most)
    }
}

pub fn limits(connection: &Connection, project: ProjectId) -> Result<Limits> {
    Ok(agents_limits_store::limits(connection, project)?.unwrap_or_default())
}

/// By everyone who worked in the project, while they were in it.
pub fn tokens_of_project(connection: &Connection, project: ProjectId) -> Result<Tokens> {
    agents_limits_store::tokens_of_project(connection, project)
}

/// The workers that have a task or a message to work on. The leader doesn't count.
pub fn busy_workers(connection: &Connection, project: ProjectId) -> Result<Vec<AgentId>> {
    let mut busy = Vec::new();
    for (agent, role) in members(connection, project)? {
        if is_busy(connection, agent, role)? {
            busy.push(agent);
        }
    }
    Ok(busy)
}

fn is_busy(connection: &Connection, agent: AgentId, role: Role) -> Result<bool> {
    Ok(role != Role::Leader && has_work(connection, agent, role)?)
}

pub(crate) fn has_work(connection: &Connection, agent: AgentId, role: Role) -> Result<bool> {
    let has_work = role == Role::WorkerWithTask
        || agents_store::active_turn(connection, agent)?.is_some()
        || agents_store::next_in_queue(connection, agent)?.is_some()
        || agents_usage_store::limit(connection, agent)?.is_some();
    Ok(has_work && is_active(connection, agent)?)
}

/// Call this in the transaction that gives work to `agent`, or to a new one. Others can't get in between.
pub fn check_room(connection: &Connection, project: Option<ProjectId>, agent: Option<AgentId>) -> Result<()> {
    let Some(project) = project else { return Ok(()) };
    let Some(most) = limits(connection, project)?.workers else { return Ok(()) };
    if let Some(agent) = agent {
        let (role, own) = role(connection, agent)?;
        if own == Some(project) && (role == Role::Leader || is_busy(connection, agent, role)?) {
            return Ok(());
        }
    }
    if busy_workers(connection, project)?.len() < usize::try_from(most).unwrap_or(usize::MAX) {
        return Ok(());
    }
    let text = match most {
        0 => "No worker can start before the user has approved the project.".into(),
        1 => "The project can have one worker at once. Wait until it has finished.".into(),
        _ => format!("The project can have {most} workers at once. Wait until one has finished."),
    };
    Err(Error::conflict("project_full", text))
}

/// Whether the agent has to wait with its next turn.
pub(crate) fn is_held(connection: &Connection, agent: AgentId) -> Result<bool> {
    if is_archived(connection, agent)? || is_out_of_tokens(connection, agent)? {
        return Ok(true);
    }
    let (_, Some(project)) = role(connection, agent)? else { return Ok(false) };
    let Some(limits) = agents_limits_store::limits(connection, project)? else { return Ok(false) };
    Ok(limits.hold(agents_limits_store::tokens_of_project(connection, project)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_waits_exactly_when_it_is_paused_or_its_tokens_are_used_up() {
        let limits = |tokens, paused| Limits { workers: None, tokens, paused };
        let used = |new| Tokens { new, cached: 1000 };
        for (limits, used, holds) in [
            (limits(None, false), used(u64::MAX), false),
            (limits(None, true), used(0), true),
            (limits(Some(10), false), used(9), false),
            (limits(Some(10), false), used(10), true),
            (limits(Some(10), true), used(0), true),
        ] {
            assert_eq!(limits.hold(used), holds, "{limits:?} {used:?}");
        }
    }
}

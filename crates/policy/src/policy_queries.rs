use huxflux_kernel::{AgentId, Result};
use jiff::Timestamp;
use rusqlite::Connection;

use crate::{
    policy_levels::{Action, Level, Scope, effective},
    policy_model::{Grant, Request, Subject},
    policy_store,
};

/// The level that applies to this agent now.
pub fn level_for(connection: &Connection, subject: Subject, action: Action) -> Result<Level> {
    let level = |scope| policy_store::level(connection, scope, action);
    let project = subject.project.map(|project| level(Scope::Project(project))).transpose()?.flatten();
    Ok(effective(action, level(Scope::Default)?, project, level(Scope::Agent(subject.agent))?))
}

pub fn levels_for(connection: &Connection, subject: Subject) -> Result<Vec<(Action, Level)>> {
    Action::ALL.iter().map(|action| Ok((*action, level_for(connection, subject, *action)?))).collect()
}

pub fn active_grants(connection: &Connection, agent: AgentId, now: Timestamp) -> Result<Vec<Grant>> {
    let mut grants = policy_store::open_grants(connection, None)?;
    grants.retain(|grant| grant.agent == agent && grant.is_active(now));
    Ok(grants)
}

/// Questions the user has not answered yet, oldest first.
pub fn waiting_requests(connection: &Connection) -> Result<Vec<Request>> {
    policy_store::waiting_requests(connection)
}

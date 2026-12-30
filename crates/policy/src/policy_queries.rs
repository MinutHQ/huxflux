use huxflux_kernel::{AgentId, Result};
use jiff::Timestamp;
use rusqlite::Connection;

use crate::{
    policy_levels::{Action, Level, Scope, effective},
    policy_model::{Grant, Request, Setting, Subject},
    policy_store,
};

pub fn level_for(connection: &Connection, subject: Subject, action: Action) -> Result<Level> {
    let level = |scope| policy_store::level(connection, scope, action);
    let project = subject.project.map(|project| level(Scope::Project(project))).transpose()?.flatten();
    Ok(effective(action, level(Scope::Default)?, project, level(Scope::Agent(subject.agent))?))
}

pub fn levels_for(connection: &Connection, subject: Subject) -> Result<Vec<(Action, Level)>> {
    Action::ALL.iter().map(|action| Ok((*action, level_for(connection, subject, *action)?))).collect()
}

/// The policy as someone who changes it in this scope should see it.
pub(crate) fn settings(connection: &Connection, scope: Scope) -> Result<Vec<Setting>> {
    let level = |action| match scope {
        Scope::Agent(agent) => level_for(connection, Subject { agent, project: None }, action),
        Scope::Default | Scope::Project(_) => {
            let own = policy_store::level(connection, scope, action)?;
            Ok(effective(action, policy_store::level(connection, Scope::Default, action)?, own, None))
        }
    };
    let setting = |action: &Action| {
        let set = policy_store::level(connection, scope, *action)?;
        Ok(Setting { action: *action, level: level(*action)?, set })
    };
    Action::ALL.iter().map(setting).collect()
}

/// Of one agent, or of all.
pub fn active_grants(connection: &Connection, agent: Option<AgentId>, now: Timestamp) -> Result<Vec<Grant>> {
    let mut grants = policy_store::open_grants(connection, None)?;
    grants.retain(|grant| agent.is_none_or(|agent| grant.agent == agent) && grant.is_active(now));
    Ok(grants)
}

pub fn waiting_requests(connection: &Connection) -> Result<Vec<Request>> {
    policy_store::waiting_requests(connection)
}

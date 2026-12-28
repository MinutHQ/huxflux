use huxflux_kernel::{Error, Result};
use huxflux_store::{NewEvent, Tx};

use crate::{
    commands::revoke_grant::end_and_publish,
    policy_levels::{Action, Level, Scope},
    policy_model::{Caller, Subject},
    policy_queries::level_for,
    policy_store,
};

/// Changes how freely something may be done. `None` removes what was set in this scope.
/// An agent may only make its own permissions stricter. If the user says "ask me first", `IfTold` lets
/// them allow it again in conversation, while `Ask` can only be undone in the settings.
pub fn set_level(
    tx: &mut Tx<'_>,
    caller: Caller,
    scope: Scope,
    action: Action,
    level: Option<Level>,
) -> Result<()> {
    if let Caller::Agent(subject) = caller {
        let current = level_for(tx.connection(), subject, action)?;
        if scope != Scope::Agent(subject.agent) || level.is_none_or(|level| level > current) {
            return Err(Error::denied("only_stricter", "An agent can only reduce its own permissions."));
        }
    }
    save(tx, caller, scope, action, level)
}

pub(crate) fn save(
    tx: &mut Tx<'_>,
    caller: Caller,
    scope: Scope,
    action: Action,
    level: Option<Level>,
) -> Result<()> {
    if policy_store::level(tx.connection(), scope, action)? == level {
        return Ok(());
    }
    policy_store::save_level(tx.connection(), scope, action, level)?;
    let topic = match scope {
        Scope::Default => "policy".into(),
        Scope::Project(project) => format!("project:{project}"),
        Scope::Agent(agent) => format!("agent:{agent}"),
    };
    let data = serde_json::json!({ "action": action, "level": level });
    tx.publish(NewEvent { topic, kind: "policy.changed", actor: Some(caller.name()), data })?;
    end_grants_without_if_told(tx, caller, action)
}

/// A grant lives only while the level is "if told". Otherwise an old one could come back to life
/// when the level is changed again.
fn end_grants_without_if_told(tx: &mut Tx<'_>, caller: Caller, action: Action) -> Result<()> {
    for grant in policy_store::open_grants(tx.connection(), Some(action))? {
        let subject = Subject { agent: grant.agent, project: grant.project };
        if level_for(tx.connection(), subject, action)? != Level::IfTold {
            end_and_publish(tx, caller, &grant)?;
        }
    }
    Ok(())
}

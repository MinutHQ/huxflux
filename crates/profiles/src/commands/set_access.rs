use huxflux_kernel::Result;
use huxflux_policy::{Caller, Scope};
use huxflux_store::{NewEvent, Tx};

use crate::{profiles_events::ProfileEvent, profiles_model::Access, profiles_queries, profiles_store};

/// Applies from the next turn on. `None` removes what was chosen in this scope.
pub fn set_access(tx: &mut Tx<'_>, caller: Caller, scope: Scope, access: Option<Access>) -> Result<()> {
    caller.require_user()?;
    save(tx, caller, scope, access)
}

pub(crate) fn save(tx: &mut Tx<'_>, caller: Caller, scope: Scope, access: Option<Access>) -> Result<()> {
    if let Some(access) = access {
        access.check_browser(caller, scope)?;
        profiles_queries::content(tx.connection(), access.profile)?;
    }
    if profiles_store::access(tx.connection(), scope)? == access {
        return Ok(());
    }
    profiles_store::save_access(tx.connection(), scope, access)?;
    let topic = match scope {
        Scope::Default => "profiles".into(),
        Scope::Project(project) => format!("project:{project}"),
        Scope::Agent(agent) => format!("agent:{agent}"),
    };
    tx.publish(NewEvent::new(
        topic,
        Some(caller.name()),
        &ProfileEvent::AccessChanged { scope: scope.to_string(), access },
    )?)
}

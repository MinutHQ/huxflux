use huxflux_kernel::{AgentId, Result};
use huxflux_store::Tx;

use crate::{
    commands::set_level::save,
    policy_levels::{Action, Scope},
    policy_model::Caller,
    policy_store,
};

/// For an agent that starts another one, so that the new one may never do more. Grants are not passed on.
pub fn copy_levels(tx: &mut Tx<'_>, from: AgentId, to: AgentId) -> Result<()> {
    for action in Action::ALL {
        if let Some(level) = policy_store::level(tx.connection(), Scope::Agent(from), *action)? {
            save(tx, Caller::User, Scope::Agent(to), *action, Some(level))?;
        }
    }
    Ok(())
}

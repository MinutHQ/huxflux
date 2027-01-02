use huxflux_kernel::{AgentId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_model::agent_not_found,
    agents_naming::NameSource,
    agents_naming_flow::{name_automatically, rename},
    agents_store,
};

/// The user's name stays, whatever the work becomes. `None` turns automatic names on again.
pub fn rename_agent(tx: &mut Tx<'_>, caller: Caller, id: AgentId, name: Option<&str>) -> Result<()> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    match name {
        Some(name) => rename(tx, agent, check_name(name)?.to_owned(), NameSource::User, Some(caller)),
        None => name_automatically(tx, agent, caller),
    }
}

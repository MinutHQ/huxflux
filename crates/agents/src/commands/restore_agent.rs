use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_archive_flow::bring_back, agents_archive_store::is_archived, agents_flow::go_on,
    agents_model::agent_not_found, agents_store,
};

/// Brings an archived chat back. Messages that waited in its queue are sent now.
pub fn restore_agent(tx: &mut Tx<'_>, caller: Caller, id: AgentId) -> Result<()> {
    caller.require_user()?;
    agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    if !is_archived(tx.connection(), id)? {
        return Ok(());
    }
    bring_back(tx, caller, id)?;
    go_on(tx, id)
}

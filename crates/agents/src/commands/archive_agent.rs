use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{agents_archive_flow::put_away, agents_model::agent_not_found, agents_store};

/// Stops what it does and puts the chat away. Its conversation, its queue and its workspace stay.
pub fn archive_agent(tx: &mut Tx<'_>, caller: Caller, id: AgentId) -> Result<()> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    put_away(tx, Some(caller), &agent)
}

use huxflux_kernel::{AgentId, Result};
use huxflux_store::Tx;

use crate::tools_store;

/// Nothing that still runs can call tools for this agent.
pub fn forget_token(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    tools_store::forget_token_hash(tx.connection(), agent)
}

use huxflux_kernel::{AgentId, Error, Result};
use huxflux_store::Tx;

use crate::tools_store;

/// Replaces the agent's earlier token. The caller makes sure that the agent's own machine sent this.
pub fn save_token(tx: &mut Tx<'_>, agent: AgentId, hash: &str) -> Result<()> {
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::invalid("invalid_hash", "This is not the hash of a token."));
    }
    let owner = tools_store::agent_with_token(tx.connection(), hash)?;
    if owner.is_some_and(|owner| owner != agent) {
        return Err(Error::conflict("token_in_use", "Another agent has this token."));
    }
    tools_store::save_token_hash(tx.connection(), agent, hash)
}

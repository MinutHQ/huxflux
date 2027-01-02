use huxflux_kernel::Result;
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use serde_json::Value;

use crate::{tools_queries::authenticate, tools_registry::Tools};

/// The token is checked in the same transaction as the work, so an agent that has just ended can't do anything.
pub fn call_tool(
    tx: &mut Tx<'_>,
    tools: &Tools,
    token: &str,
    name: &str,
    arguments: Value,
) -> Result<Attempted<String>> {
    let identity = authenticate(tx.connection(), tools, token)?;
    tools.usable(tx.connection(), identity.role, name)?.call(tx, Caller::Agent(identity.subject), arguments)
}

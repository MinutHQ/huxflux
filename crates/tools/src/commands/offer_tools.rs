use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::{tools_model::Role, tools_registry::Tools, tools_store};

/// Call this when the hub starts, before any turn, so that `tool_names` fits the tools of this version.
pub fn offer_tools(tx: &mut Tx<'_>, tools: &Tools) -> Result<()> {
    tools_store::clear_offered(tx.connection())?;
    for role in Role::ALL {
        for tool in tools.definitions(role) {
            tools_store::add_offered(tx.connection(), role, &tool.name)?;
        }
    }
    tools_store::clear_added_twice(tx.connection())
}

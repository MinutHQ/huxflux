use huxflux_kernel::{Error, Result};
use huxflux_store::Tx;

use crate::{
    tools_added::{AddedTool, Audience},
    tools_store,
};

/// Replaces all tools of this source. Agents get them from their next turn. The caller checks who may do this.
pub fn add_tools(tx: &mut Tx<'_>, source: &str, tools: &[AddedTool], audience: Audience) -> Result<()> {
    tools_store::clear_added(tx.connection(), source)?;
    for tool in tools {
        tool.check()?;
        let is_taken = tools_store::is_offered(tx.connection(), &tool.name)?
            || tools_store::source_of(tx.connection(), &tool.name)?.is_some();
        if is_taken {
            let text = format!("There already is a tool called {}.", tool.name);
            return Err(Error::conflict("tool_twice", text));
        }
        tools_store::add_added(tx.connection(), source, tool, audience)?;
    }
    Ok(())
}

//! Gives an agent's program access to the hub's tools.

use huxflux_harness::ToolServer;
use huxflux_kernel::{Error, Result, Token};
use huxflux_protocol::{AGENT_TOKEN, AgentToken, StartTurn};

use crate::{runner_buffer::Write, runner_commands::Tools};

/// `None` if the hub has no tools for this agent. Every program gets a new token, made here. Only its hash leaves
/// this machine, so the token is in no command, event or file.
pub(crate) async fn tool_server(tools: &Tools, start: &StartTurn) -> Result<Option<ToolServer>> {
    if start.tools.is_empty() {
        return Ok(None);
    }
    let url = tools.setup.tools_url.clone().ok_or_else(|| {
        Error::conflict("no_tools_address", "This runner doesn't know where the hub's tools are.")
    })?;
    let token = Token::generate("agent")?;
    let data = serde_json::to_value(AgentToken { agent: start.agent, hash: token.hash() })?;
    tools.buffer.add(Write::Event { kind: AGENT_TOKEN, data }).await?;
    // The first call can come at once, and the hub must know the token by then.
    tools.buffer.until_acknowledged().await?;
    Ok(Some(ToolServer { url, token }))
}

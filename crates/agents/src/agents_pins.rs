use huxflux_kernel::{AgentId, Result};
use rusqlite::Connection;

use crate::{agents_entries::Entry, agents_entry_store, agents_model::agent_not_found, agents_store};

/// In one chat, because all of them are shown at once.
pub(crate) const MOST_PINS: usize = 100;

/// What the user pinned in the version of the chat that is shown, in the order of the chat.
pub fn pins(connection: &Connection, agent: AgentId) -> Result<Vec<Entry>> {
    agents_store::agent(connection, agent)?.ok_or_else(agent_not_found)?;
    agents_entry_store::pinned(connection, agent)
}

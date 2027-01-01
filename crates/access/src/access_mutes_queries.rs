use huxflux_kernel::{AgentId, ConnectionId, Error, Result};
use rusqlite::Connection;

use crate::access_mutes_store;

/// Without `agent`, whether it is muted everywhere.
pub fn is_muted(connection: &Connection, id: ConnectionId, agent: Option<AgentId>) -> Result<bool> {
    Ok(access_mutes_store::mutes(connection, id)?.iter().any(|muted| muted.is_none() || *muted == agent))
}

/// An error if it may not write here.
pub fn check_not_muted(connection: &Connection, id: ConnectionId, agent: Option<AgentId>) -> Result<()> {
    if is_muted(connection, id, agent)? {
        return Err(Error::denied("muted", "The user of this hub has muted you. Your work goes on."));
    }
    Ok(())
}

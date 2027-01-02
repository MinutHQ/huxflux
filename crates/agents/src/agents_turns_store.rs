use huxflux_kernel::{AgentId, Result, TurnId};
use rusqlite::{Connection, params};

use crate::{agents_model::Turn, agents_rows::turn_row, agents_store::many};

/// Newest first, without those in a version that the user left.
pub(crate) fn turns_before(
    connection: &Connection,
    agent: AgentId,
    before: Option<TurnId>,
    limit: u32,
) -> Result<Vec<Turn>> {
    // IDs sort by time.
    let sql = "SELECT * FROM agents_turns WHERE agent = ?1 AND hidden = 0 AND (?2 IS NULL OR id < ?2)
               ORDER BY id DESC LIMIT ?3";
    let before = before.map(|turn| turn.to_string());
    many(connection, sql, params![agent.to_string(), before, limit], turn_row)
}

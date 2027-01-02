use huxflux_kernel::{AgentId, EntryId, Result, TurnId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    agents_doing::Doing,
    agents_rows::{id, parsed},
    agents_store::many,
};

/// A use of a tool began, or says more about itself. An earlier one that goes on changes nothing.
pub(crate) fn save_doing(
    connection: &Connection,
    turn: TurnId,
    entry: EntryId,
    is_new: bool,
    doing: &Doing,
) -> Result<()> {
    let sql =
        "UPDATE agents_turns SET doing = ?3, doing_entry = ?2, doing_told = (doing IS ?3 AND doing_told)
               WHERE id = ?1 AND (?4 OR doing_entry = ?2)";
    let doing = serde_json::to_string(doing)?;
    connection.prepare_cached(sql)?.execute(params![turn.to_string(), entry.to_string(), doing, is_new])?;
    Ok(())
}

/// Whether there is something that clients haven't heard of.
pub(crate) fn has_news(connection: &Connection) -> Result<bool> {
    let sql = "SELECT 1 FROM agents_turns WHERE ended = 0 AND doing_told = 0 LIMIT 1";
    Ok(connection.prepare_cached(sql)?.query_row([], |_| Ok(())).optional()?.is_some())
}

/// What clients haven't heard of. From now on, they have.
pub(crate) fn take_news(connection: &Connection) -> Result<Vec<(AgentId, Option<Doing>)>> {
    let sql = "SELECT agent, doing FROM agents_turns WHERE ended = 0 AND doing_told = 0 ORDER BY id";
    let news = many(connection, sql, [], |row| Ok((id(row, "agent")?, parsed(row, "doing")?)))?;
    connection
        .prepare_cached("UPDATE agents_turns SET doing_told = 1 WHERE ended = 0 AND doing_told = 0")?
        .execute([])?;
    Ok(news)
}

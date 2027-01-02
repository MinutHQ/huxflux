use huxflux_kernel::{AgentId, EntryId, Result, TurnId};
use huxflux_protocol::Author;
use rusqlite::{Connection, params};

use crate::{agents_earlier::EarlierMessage, agents_model::AgentRecord, agents_rows::id, agents_store::one};

pub(crate) fn add_turn(
    connection: &Connection,
    turn: TurnId,
    agent: &AgentRecord,
    message: EntryId,
) -> Result<()> {
    let sql = "INSERT INTO agents_turns (id, agent, message, state, ended, confirmed, harness, copied)
               VALUES (?1, ?2, ?3, 'finished', 1, 1, ?4, 1)";
    let values = [turn.to_string(), agent.id.to_string(), message.to_string(), agent.harness.clone()];
    connection.prepare_cached(sql)?.execute(values)?;
    Ok(())
}

pub(crate) fn last_turn(connection: &Connection, agent: AgentId) -> Result<Option<TurnId>> {
    let sql = "SELECT id FROM agents_turns WHERE agent = ?1 ORDER BY id DESC LIMIT 1";
    one(connection, sql, [agent.to_string()], |row| id(row, "id"))
}

/// The sender is only a name, so it can't be the author.
pub(crate) fn add_message(
    connection: &Connection,
    agent: AgentId,
    turn: TurnId,
    message: EntryId,
    earlier: &EarlierMessage,
) -> Result<()> {
    let sql = "INSERT INTO agents_messages (id, agent, about, text, state, sent_at_ms, turn, sender)
               VALUES (?1, ?2, ?3, ?4, 'delivered', ?5, ?6, ?7)";
    let author = if earlier.sender.is_some() { Author::Huxflux {} } else { Author::User {} };
    connection.prepare_cached(sql)?.execute(params![
        message.to_string(),
        agent.to_string(),
        earlier.sender.as_ref().map(|sender| format!("sender:{sender}")),
        earlier.text,
        earlier.sent_at_ms,
        turn.to_string(),
        serde_json::to_string(&author)?,
    ])?;
    Ok(())
}

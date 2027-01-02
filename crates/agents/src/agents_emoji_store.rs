use huxflux_kernel::{AgentId, EntryId, Result};
use rusqlite::{Connection, Row, params};

use crate::{
    agents_emoji::{ReactedBy, Reaction},
    agents_entries::Entry,
    agents_entry_store::visible_entry,
    agents_rows::{id, state_of},
    agents_store::{many, one},
};

pub(crate) fn reactions_on(connection: &Connection, entry: EntryId) -> Result<Vec<Reaction>> {
    let sql = "SELECT emoji, by, at_ms FROM agents_emoji WHERE entry = ?1 ORDER BY position";
    let row = |row: &Row<'_>| {
        let by = state_of(row, "by", &ReactedBy::ALL, ReactedBy::as_str)?;
        Ok(Reaction { emoji: row.get("emoji")?, by, at_ms: row.get("at_ms")? })
    };
    many(connection, sql, [entry.to_string()], row)
}

/// False if it was there.
pub(crate) fn add(
    connection: &Connection,
    (agent, entry): (AgentId, EntryId),
    Reaction { emoji, by, at_ms }: &Reaction,
) -> Result<bool> {
    let sql = "INSERT INTO agents_emoji (agent, entry, emoji, by, at_ms) VALUES (?1, ?2, ?3, ?4, ?5)
               ON CONFLICT DO NOTHING";
    let (agent, entry) = (agent.to_string(), entry.to_string());
    Ok(connection.execute(sql, params![agent, entry, emoji, by.as_str(), at_ms])? > 0)
}

pub(crate) fn remove(connection: &Connection, entry: EntryId, by: ReactedBy, emoji: &str) -> Result<bool> {
    let sql = "DELETE FROM agents_emoji WHERE entry = ?1 AND by = ?2 AND emoji = ?3";
    Ok(connection.execute(sql, [&entry.to_string(), by.as_str(), emoji])? > 0)
}

/// What the user put on entries and the agent doesn't know yet. From now on, it hears of it with this message, also if
/// that has to be sent again. What it should have heard with one that never arrived comes too.
pub(crate) fn untold(
    connection: &Connection,
    agent: AgentId,
    message: EntryId,
) -> Result<Vec<(Entry, String)>> {
    let (agent_id, message) = (agent.to_string(), message.to_string());
    let sql = "UPDATE agents_emoji SET told_with = ?2 WHERE agent = ?1 AND by = 'user' AND (told_with IS NULL
               OR told_with IN (SELECT id FROM agents_messages WHERE agent = ?1 AND state IN ('failed', 'cancelled')))";
    connection.execute(sql, [&agent_id, &message])?;
    let sql = "SELECT entry, emoji FROM agents_emoji WHERE agent = ?1 AND told_with = ?2 ORDER BY position";
    let row = |row: &Row<'_>| Ok((id::<EntryId>(row, "entry")?, row.get::<_, String>("emoji")?));
    let mut found = Vec::new();
    for (entry, emoji) in many(connection, sql, [&agent_id, &message], row)? {
        found.extend(visible_entry(connection, agent, entry)?.map(|entry| (entry, emoji)));
    }
    Ok(found)
}

/// A copy of the chat begins with the same, and its agent reads them in what is handed over.
pub(crate) fn copy(connection: &Connection, from: EntryId, (agent, to): (AgentId, EntryId)) -> Result<()> {
    let sql = "INSERT INTO agents_emoji (agent, entry, emoji, by, at_ms, told_with)
               SELECT ?2, ?3, emoji, by, at_ms, 'copied' FROM agents_emoji WHERE entry = ?1 ORDER BY position";
    connection.execute(sql, [from.to_string(), agent.to_string(), to.to_string()])?;
    Ok(())
}

/// The newest message to the agent that has these words, or the newest of the user.
pub(crate) fn message_with(
    connection: &Connection,
    agent: AgentId,
    words: Option<&str>,
) -> Result<Option<EntryId>> {
    let sql = "SELECT m.id FROM agents_messages m JOIN agents_entries e ON e.id = m.id
               WHERE m.agent = ?1 AND m.to_worker = 1
               AND iif(?2 IS NULL, m.sender ->> '$.kind' = 'user', instr(m.text, ?2) > 0)
               AND e.turn NOT IN (SELECT id FROM agents_turns WHERE agent = ?1 AND hidden = 1)
               ORDER BY e.position DESC LIMIT 1";
    one(connection, sql, params![agent.to_string(), words], |row| id(row, "id"))
}

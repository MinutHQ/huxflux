use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, EntryId, Result, TurnId};
use huxflux_protocol::Quote;
use rusqlite::{Connection, Row};

use crate::{
    agents_rows::{id, parsed},
    agents_store::{many, one},
};

/// Those that belong to a turn, in the order in which they were sent.
pub(crate) fn messages(connection: &Connection, agent: AgentId) -> Result<Vec<(EntryId, TurnId)>> {
    let sql = "SELECT id, turn FROM agents_messages
               WHERE agent = ?1 AND turn IS NOT NULL AND state <> 'waiting' ORDER BY position";
    let row = |row: &Row<'_>| Ok((id(row, "id")?, id(row, "turn")?));
    many(connection, sql, [agent.to_string()], row)
}

pub(crate) fn copy_message(
    connection: &Connection,
    message: EntryId,
    new: EntryId,
    agent: AgentId,
    turn: TurnId,
) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_messages (id, agent, author, approval, about, text, files, state, sent_at_ms, turn,
             is_command, sender, connection, tags, to_worker, reply_to)
         SELECT ?2, ?3, author, approval, about, text, files, state, sent_at_ms, ?4, is_command, sender, connection,
             tags, to_worker, reply_to
         FROM agents_messages WHERE id = ?1",
        [message.to_string(), new.to_string(), agent.to_string(), turn.to_string()],
    )?;
    Ok(())
}

/// What a copied message answers is in the copy too.
pub(crate) fn answer_copies(
    connection: &Connection,
    message: EntryId,
    same: &BTreeMap<EntryId, EntryId>,
) -> Result<()> {
    let sql = "SELECT reply_to FROM agents_messages WHERE id = ?1";
    let quote: Option<Quote> =
        one(connection, sql, [message.to_string()], |row| parsed(row, "reply_to"))?.flatten();
    let Some((quote, copied)) = quote.and_then(|quote| same.get(&quote.entry).map(|copied| (quote, *copied)))
    else {
        return Ok(());
    };
    let quote = serde_json::to_string(&Quote { entry: copied, ..quote })?;
    connection
        .execute("UPDATE agents_messages SET reply_to = ?2 WHERE id = ?1", [message.to_string(), quote])?;
    Ok(())
}

/// The machine kept no files for the copy yet, so `saved` stays 0.
pub(crate) fn copy_turn(
    connection: &Connection,
    turn: TurnId,
    new: TurnId,
    agent: AgentId,
    message: EntryId,
) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_turns (id, agent, message, state, ended, confirmed, failure_code, failure_message,
             harness, account, handover, session, cursor, tokens, copied)
         SELECT ?2, ?3, ?4, state, 1, confirmed, failure_code, failure_message,
             harness, account, handover, session, cursor, tokens, 1 FROM agents_turns WHERE id = ?1",
        [turn.to_string(), new.to_string(), agent.to_string(), message.to_string()],
    )?;
    Ok(())
}

/// With how they are set, but without what they know.
pub(crate) fn copy_harnesses(connection: &Connection, from: AgentId, to: AgentId) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_harnesses (agent, harness, settings, offered_settings, unreported)
         SELECT ?2, harness, settings, offered_settings, unreported FROM agents_harnesses WHERE agent = ?1
         ON CONFLICT DO UPDATE SET offered_settings = excluded.offered_settings,
             unreported = excluded.unreported",
        [from.to_string(), to.to_string()],
    )?;
    Ok(())
}

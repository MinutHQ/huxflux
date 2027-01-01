use huxflux_kernel::{AgentId, ConnectionId, EntryId, Result, TurnId};
use huxflux_protocol::Tag;
use rusqlite::{Connection, Row, params};

use crate::{
    agents_rows::id,
    agents_store::{many, one},
    agents_tags::ToBot,
};

pub(crate) struct SavedMention {
    pub(crate) entry: EntryId,
    pub(crate) agent: AgentId,
    pub(crate) text: String,
}

pub(crate) fn talked(connection: &Connection, agent: AgentId) -> Result<u32> {
    let sql = "SELECT talked FROM agents WHERE id = ?1";
    Ok(one(connection, sql, [agent.to_string()], |row| row.get("talked"))?.unwrap_or_default())
}

pub(crate) fn set_talked(connection: &Connection, agent: AgentId, talked: u32) -> Result<()> {
    connection.execute("UPDATE agents SET talked = ?2 WHERE id = ?1", params![agent.to_string(), talked])?;
    Ok(())
}

/// What waits for the user because a bot and the worker wrote each other too much, the oldest first.
pub(crate) fn held(connection: &Connection, agent: Option<AgentId>) -> Result<Vec<ToBot>> {
    let sql = "SELECT id AS entry, connection AS bot, agent, 0 AS by_worker FROM agents_messages
               WHERE held = 1 AND state = 'waiting' AND (?1 IS NULL OR agent = ?1)
               UNION ALL
               SELECT entry, bot, agent, 1 FROM agents_to_bots
               WHERE held = 1 AND done = 0 AND (?1 IS NULL OR agent = ?1)
               ORDER BY entry";
    many(connection, sql, [agent.map(|agent| agent.to_string())], to_bot)
}

/// True if anything was held.
pub(crate) fn release(connection: &Connection, agent: AgentId) -> Result<bool> {
    let messages = "UPDATE agents_messages SET held = 0 WHERE agent = ?1 AND held = 1";
    let to_bots = "UPDATE agents_to_bots SET held = 0 WHERE agent = ?1 AND held = 1";
    let agent = agent.to_string();
    Ok(connection.execute(messages, [&agent])? + connection.execute(to_bots, [&agent])? > 0)
}

fn to_bot(row: &Row<'_>) -> rusqlite::Result<ToBot> {
    Ok(ToBot {
        entry: id(row, "entry")?,
        bot: id(row, "bot")?,
        agent: id(row, "agent")?,
        by_worker: row.get("by_worker")?,
    })
}

pub(crate) fn add_to_bot(connection: &Connection, new: &ToBot, is_held: bool) -> Result<()> {
    let sql = "INSERT INTO agents_to_bots (entry, bot, agent, by_worker, held) VALUES (?1, ?2, ?3, ?4, ?5)
               ON CONFLICT DO NOTHING";
    let ToBot { entry, bot, agent, by_worker } = new;
    let (entry, bot, agent) = (entry.to_string(), bot.to_string(), agent.to_string());
    connection.execute(sql, params![entry, bot, agent, by_worker, is_held])?;
    Ok(())
}

/// Those that can be sent, the oldest first.
pub(crate) fn waiting_for_bots(connection: &Connection) -> Result<Vec<ToBot>> {
    let sql = "SELECT * FROM agents_to_bots WHERE done = 0 AND held = 0 ORDER BY entry, bot";
    many(connection, sql, [], to_bot)
}

/// Missing if it has its answer already.
pub(crate) fn open_to_bot(
    connection: &Connection,
    entry: EntryId,
    bot: ConnectionId,
) -> Result<Option<ToBot>> {
    let sql = "SELECT * FROM agents_to_bots WHERE entry = ?1 AND bot = ?2 AND done = 0 AND held = 0";
    one(connection, sql, [entry.to_string(), bot.to_string()], to_bot)
}

pub(crate) fn finish_to_bot(connection: &Connection, entry: EntryId, bot: ConnectionId) -> Result<()> {
    let sql = "UPDATE agents_to_bots SET done = 1 WHERE entry = ?1 AND bot = ?2";
    connection.execute(sql, [entry.to_string(), bot.to_string()])?;
    Ok(())
}

/// Every bot that was ever tagged in this chat.
pub(crate) fn tagged_bots(connection: &Connection, agent: AgentId) -> Result<Vec<ConnectionId>> {
    let sql = "SELECT DISTINCT bot FROM agents_to_bots WHERE agent = ?1 ORDER BY bot";
    many(connection, sql, [agent.to_string()], |row| id(row, "bot"))
}

/// What the worker said last in a turn.
pub(crate) fn last_words(connection: &Connection, turn: TurnId) -> Result<Option<EntryId>> {
    let sql =
        "SELECT id FROM agents_entries WHERE turn = ?1 AND kind = 'text' ORDER BY position DESC LIMIT 1";
    one(connection, sql, [turn.to_string()], |row| id(row, "id"))
}

pub(crate) fn set_tags(connection: &Connection, entry: EntryId, tags: &[Tag]) -> Result<()> {
    let sql = "UPDATE agents_entries SET content = json_set(content, '$.tags', json(?2)) WHERE id = ?1";
    connection.execute(sql, [entry.to_string(), serde_json::to_string(tags)?])?;
    Ok(())
}

pub(crate) fn add_mention(connection: &Connection, new: &SavedMention) -> Result<()> {
    let sql = "INSERT INTO agents_mentions (entry, agent, text) VALUES (?1, ?2, ?3)
               ON CONFLICT DO NOTHING";
    connection.execute(sql, [&new.entry.to_string(), &new.agent.to_string(), &new.text])?;
    Ok(())
}

pub(crate) fn open_mentions(connection: &Connection) -> Result<Vec<SavedMention>> {
    let row = |row: &Row<'_>| {
        Ok(SavedMention { entry: id(row, "entry")?, agent: id(row, "agent")?, text: row.get("text")? })
    };
    many(connection, "SELECT * FROM agents_mentions WHERE open = 1 ORDER BY entry", [], row)
}

/// The chat that it was in, if it was still open.
pub(crate) fn close_mention(connection: &Connection, entry: EntryId) -> Result<Option<AgentId>> {
    let sql = "UPDATE agents_mentions SET open = 0 WHERE entry = ?1 AND open = 1 RETURNING agent";
    one(connection, sql, [entry.to_string()], |row| id(row, "agent"))
}

pub(crate) fn close_mentions_in(connection: &Connection, agent: AgentId) -> Result<()> {
    let sql = "UPDATE agents_mentions SET open = 0 WHERE agent = ?1 AND open = 1";
    connection.execute(sql, [agent.to_string()])?;
    Ok(())
}

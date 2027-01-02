//! The transcript.

use huxflux_kernel::{AgentId, EntryId, Result, TurnId};
use huxflux_store::next_seq;
use rusqlite::{Connection, params};
use serde_json::Value;

use crate::{
    agents_entries::Entry,
    agents_model::Turn,
    agents_rows::entry_row,
    agents_store::{many, one},
};

/// False if this turn has no such entry.
pub(crate) fn replace_entry(
    connection: &Connection,
    turn: TurnId,
    id: EntryId,
    kind: &str,
    content: &Value,
) -> Result<bool> {
    let sql = "UPDATE agents_entries SET content = ?3
               WHERE id = ?1 AND turn = ?2 AND kind = ?4 AND content IS NOT NULL";
    let id = id.to_string();
    let changed =
        connection.prepare_cached(sql)?.execute([&id, &turn.to_string(), &content.to_string(), kind])?;
    if changed > 0 {
        let sql = "DELETE FROM agents_entry_text WHERE entry = ?1";
        connection.prepare_cached(sql)?.execute([&id])?;
    }
    Ok(changed > 0)
}

/// False if this turn has no such entry with text.
pub(crate) fn add_text(connection: &Connection, turn: TurnId, id: EntryId, text: &str) -> Result<bool> {
    let id = id.to_string();
    let sql =
        "SELECT 1 FROM agents_entries WHERE id = ?1 AND turn = ?2 AND json_type(content, '$.text') = 'text'";
    let has_text = connection.prepare_cached(sql)?.exists([&id, &turn.to_string()])?;
    if has_text {
        // In one statement, SQLite would prepare to undo every single piece.
        let sql = "INSERT INTO agents_entry_text (entry, text) VALUES (?1, ?2)";
        connection.prepare_cached(sql)?.execute([&id, text])?;
    }
    Ok(has_text)
}

/// False if the ID was used before. Call it before the event that announces the entry.
pub(crate) fn add_entry(
    connection: &Connection,
    at_ms: Option<i64>,
    (agent, turn): (AgentId, TurnId),
    id: EntryId,
    kind: &str,
    content: Option<&Value>,
) -> Result<bool> {
    let sql = "INSERT INTO agents_entries (id, agent, turn, kind, content, seq, at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
               ON CONFLICT DO NOTHING";
    let content = content.map(Value::to_string);
    let added = connection.prepare_cached(sql)?.execute(params![
        id.to_string(),
        agent.to_string(),
        turn.to_string(),
        kind,
        content,
        next_seq(connection)?,
        at_ms,
    ])?;
    Ok(added > 0)
}

/// `None` while the tool is busy. Returns when it was done first.
pub(crate) fn save_end(connection: &Connection, id: EntryId, at_ms: Option<i64>) -> Result<Option<i64>> {
    let sql = "UPDATE agents_entries SET ended_at_ms = iif(?2 IS NULL, NULL, coalesce(ended_at_ms, ?2))
               WHERE id = ?1 RETURNING ended_at_ms";
    Ok(one(connection, sql, params![id.to_string(), at_ms], |row| row.get("ended_at_ms"))?.flatten())
}

/// Text that came in pieces is joined, and a message has what was sent. What it answers has a position only if that is
/// in the version of the chat that is shown.
const ENTRY: &str =
    "SELECT e.position, e.seq, e.id, e.turn, e.kind, coalesce(e.at_ms, m.sent_at_ms) AS at_ms, e.ended_at_ms,
    (SELECT json_group_array(json_object('emoji', o.emoji, 'by', o.by, 'at_ms', o.at_ms) ORDER BY o.position)
     FROM agents_emoji o WHERE o.entry = e.id) AS reactions,
    (SELECT p.at_ms FROM agents_pins p WHERE p.entry = e.id) AS pinned_at_ms,
    coalesce(
        (SELECT json_set(e.content, '$.text',
            json_extract(e.content, '$.text') || group_concat(t.text, '' ORDER BY t.position))
         FROM agents_entry_text t WHERE t.entry = e.id HAVING count(*) > 0),
        e.content,
        json_object('text', m.text, 'files', json(m.files), 'author',
            json(coalesce(m.sender, json_object('kind', 'huxflux'))), 'tags', json(m.tags), 'approval', m.approval, 'about', m.about,
            'command', json(iif(m.is_command, 'true', 'false')),
            'reply_to', json(iif(m.reply_to IS NULL, 'null', json_set(m.reply_to, '$.position',
                (SELECT r.position FROM agents_entries r JOIN agents_turns t ON t.id = r.turn
                 WHERE r.id = m.reply_to ->> '$.entry' AND r.agent = m.agent AND t.hidden = 0)))))
    ) AS content
    FROM agents_entries e LEFT JOIN agents_messages m ON m.id = e.id";

pub(crate) fn entry(connection: &Connection, id: EntryId) -> Result<Option<Entry>> {
    one(connection, &format!("{ENTRY} WHERE e.id = ?1"), [id.to_string()], entry_row)
}

/// What isn't in a version that the user left.
const VISIBLE: &str =
    "e.agent = ?1 AND e.turn NOT IN (SELECT id FROM agents_turns WHERE agent = ?1 AND hidden = 1)";

/// Nothing if it belongs to a version that the user left.
pub(crate) fn visible_entry(connection: &Connection, agent: AgentId, id: EntryId) -> Result<Option<Entry>> {
    let sql = format!("{ENTRY} WHERE {VISIBLE} AND e.id = ?2");
    one(connection, &sql, [agent.to_string(), id.to_string()], entry_row)
}

/// Oldest first.
pub(crate) fn pinned(connection: &Connection, agent: AgentId) -> Result<Vec<Entry>> {
    let sql = format!(
        "{ENTRY} WHERE {VISIBLE} AND e.id IN (SELECT entry FROM agents_pins WHERE agent = ?1) ORDER BY e.position"
    );
    many(connection, &sql, [agent.to_string()], entry_row)
}

/// The next ones after this position, the newest of them first.
pub(crate) fn entries_after(
    connection: &Connection,
    agent: AgentId,
    after: u64,
    limit: u32,
) -> Result<Vec<Entry>> {
    let sql = format!("{ENTRY} WHERE {VISIBLE} AND e.position > ?2 ORDER BY e.position LIMIT ?3");
    let mut found = many(connection, &sql, params![agent.to_string(), after, limit], entry_row)?;
    found.reverse();
    Ok(found)
}

/// The worker isn't told about what went only to others.
const FOR_WORKER: &str = "e.id NOT IN (SELECT id FROM agents_messages WHERE agent = ?1 AND to_worker = 0)";

/// What came after the entry at `after`, oldest first. Leaves out what the turn itself is about.
pub(crate) fn entries_since(
    connection: &Connection,
    agent: AgentId,
    after: u64,
    except: Option<&Turn>,
) -> Result<Vec<Entry>> {
    let sql = format!(
        "{ENTRY} WHERE {VISIBLE} AND {FOR_WORKER} AND e.position > ?2 AND e.turn IS NOT ?3 AND e.id IS NOT ?4
         ORDER BY e.position"
    );
    let (turn, message) =
        (except.map(|turn| turn.id.to_string()), except.map(|turn| turn.message.to_string()));
    many(connection, &sql, params![agent.to_string(), after, turn, message], entry_row)
}

/// The position of the newest entry that a handover can have, or 0. Leaves out one message.
pub(crate) fn newest(connection: &Connection, agent: AgentId, except: Option<EntryId>) -> Result<u64> {
    let sql = format!(
        "SELECT coalesce(max(e.position), 0) AS newest FROM agents_entries e
         WHERE {VISIBLE} AND {FOR_WORKER} AND e.id IS NOT ?2 AND e.kind NOT IN ('notice', 'thinking', 'compaction')"
    );
    let params = params![agent.to_string(), except.map(|id| id.to_string())];
    let newest = one(connection, &sql, params, |row| row.get("newest"))?;
    Ok(newest.unwrap_or_default())
}

/// Whether the agent said or did anything in this turn. A notice comes from its machine.
pub(crate) fn has_reply(connection: &Connection, turn: TurnId) -> Result<bool> {
    let sql = "SELECT 1 FROM agents_entries WHERE turn = ?1 AND kind NOT IN ('message', 'notice') LIMIT 1";
    Ok(one(connection, sql, [turn.to_string()], |_| Ok(()))?.is_some())
}

/// Newest first.
pub(crate) fn entries(
    connection: &Connection,
    agent: AgentId,
    before: Option<u64>,
    limit: u32,
) -> Result<Vec<Entry>> {
    let sql = format!(
        "{ENTRY} WHERE {VISIBLE} AND (?2 IS NULL OR e.position < ?2) ORDER BY e.position DESC LIMIT ?3"
    );
    many(connection, &sql, params![agent.to_string(), before, limit], entry_row)
}

use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, Result, TurnId};
use rusqlite::{Connection, Row, params};

use crate::{
    agents_reading::Marks,
    agents_rows::id,
    agents_store::{many, one},
};

/// The columns that `marks_row` reads, of the agent `a`. An open question counts only while its turn runs.
pub(crate) const MARKS: &str = "a.read_to, a.marked_unread, max(a.news, coalesce(
    (SELECT max(q.seq) FROM agents_turns t JOIN agents_questions q ON q.turn = t.id
     WHERE t.agent = a.id AND t.ended = 0 AND q.answer IS NULL), 0)) AS newest";

pub(crate) fn marks_row(row: &Row<'_>) -> rusqlite::Result<Marks> {
    Ok(Marks {
        read_to: row.get("read_to")?,
        news: row.get("newest")?,
        marked_unread: row.get("marked_unread")?,
    })
}

pub(crate) fn marks(connection: &Connection, agent: AgentId) -> Result<Option<Marks>> {
    let sql = format!("SELECT {MARKS} FROM agents a WHERE a.id = ?1 AND a.deleted_at_ms IS NULL");
    one(connection, &sql, [agent.to_string()], marks_row)
}

pub(crate) fn all_marks(connection: &Connection) -> Result<BTreeMap<AgentId, Marks>> {
    let sql = format!("SELECT a.id, {MARKS} FROM agents a WHERE a.deleted_at_ms IS NULL");
    Ok(many(connection, &sql, [], |row| Ok((id(row, "id")?, marks_row(row)?)))?.into_iter().collect())
}

/// The number of the newest entry, or 0.
pub(crate) fn last_entry(connection: &Connection, agent: AgentId) -> Result<u64> {
    let sql = "SELECT seq FROM agents_entries WHERE agent = ?1 ORDER BY position DESC LIMIT 1";
    Ok(one(connection, sql, [agent.to_string()], |row| row.get("seq"))?.unwrap_or_default())
}

pub(crate) fn save_read_to(connection: &Connection, agent: AgentId, seq: u64) -> Result<()> {
    connection.execute("UPDATE agents SET read_to = ?2 WHERE id = ?1", params![agent.to_string(), seq])?;
    Ok(())
}

pub(crate) fn save_marked_unread(connection: &Connection, agent: AgentId, seq: u64) -> Result<()> {
    let sql = "UPDATE agents SET marked_unread = ?2 WHERE id = ?1";
    connection.execute(sql, params![agent.to_string(), seq])?;
    Ok(())
}

pub(crate) fn save_news(connection: &Connection, agent: AgentId, seq: u64) -> Result<()> {
    connection.execute("UPDATE agents SET news = ?2 WHERE id = ?1", params![agent.to_string(), seq])?;
    Ok(())
}

/// False if it was dismissed before.
pub(crate) fn dismiss(connection: &Connection, turn: TurnId) -> Result<bool> {
    let sql = "UPDATE agents_turns SET dismissed = 1 WHERE id = ?1 AND dismissed = 0";
    Ok(connection.execute(sql, [turn.to_string()])? > 0)
}

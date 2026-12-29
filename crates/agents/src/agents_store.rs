use std::str::FromStr;

use huxflux_kernel::{AgentId, CommandId, EntryId, MachineId, RequestId, Result, TurnId, WorkspaceId};
use huxflux_protocol::Failure;
use rusqlite::{Connection, OptionalExtension, Params, Row, params, types::Type};
use serde_json::Value;

use crate::{
    agents_model::{AgentRecord, Entry, Message, MessageState, Question, Turn},
    agents_turn::TurnState,
};

const TURN: &str = "SELECT t.* FROM agents_turns t JOIN agents a ON a.id = t.agent";

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn optional_id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<Option<T>> {
    row.get::<_, Option<String>>(column)?.map(|text| text.parse()).transpose().map_err(broken)
}

fn id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    row.get::<_, String>(column)?.parse().map_err(broken)
}

fn json(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<Value>> {
    let text: Option<String> = row.get(column)?;
    text.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)
}

fn one<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Option<T>> {
    Ok(connection.prepare_cached(sql)?.query_row(params, read).optional()?)
}

fn many<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(connection.prepare_cached(sql)?.query_map(params, read)?.collect::<rusqlite::Result<_>>()?)
}

fn agent_row(row: &Row<'_>) -> rusqlite::Result<AgentRecord> {
    Ok(AgentRecord {
        id: id(row, "id")?,
        name: row.get("name")?,
        harness: row.get("harness")?,
        machine: id(row, "machine")?,
        workspace: id(row, "workspace")?,
        started_by: optional_id(row, "started_by")?,
        session: row.get("session")?,
    })
}

fn state_of<T: Copy>(row: &Row<'_>, all: &[T], name: fn(T) -> &'static str) -> rusqlite::Result<T> {
    let text: String = row.get("state")?;
    all.iter()
        .copied()
        .find(|state| name(*state) == text)
        .ok_or_else(|| broken(std::io::Error::other(format!("unknown state {text}"))))
}

fn turn_row(row: &Row<'_>) -> rusqlite::Result<Turn> {
    let (code, message): (Option<String>, Option<String>) =
        (row.get("failure_code")?, row.get("failure_message")?);
    Ok(Turn {
        id: id(row, "id")?,
        agent: id(row, "agent")?,
        message: id(row, "message")?,
        state: state_of(row, &TurnState::ALL, TurnState::as_str)?,
        confirmed: row.get("confirmed")?,
        failure: code.zip(message).map(|(code, message)| Failure { code, message }),
    })
}

fn message_row(row: &Row<'_>) -> rusqlite::Result<Message> {
    Ok(Message {
        id: id(row, "id")?,
        agent: id(row, "agent")?,
        author: optional_id(row, "author")?,
        text: row.get("text")?,
        state: state_of(row, &MessageState::ALL, MessageState::as_str)?,
        sent_at_ms: row.get("sent_at_ms")?,
        turn: optional_id(row, "turn")?,
    })
}

fn question_row(row: &Row<'_>) -> rusqlite::Result<Question> {
    Ok(Question {
        id: id(row, "id")?,
        turn: id(row, "turn")?,
        content: json(row, "content")?.unwrap_or_default(),
        answer: json(row, "answer")?,
    })
}

pub(crate) fn add_agent(connection: &Connection, agent: &AgentRecord) -> Result<()> {
    connection.execute(
        "INSERT INTO agents (id, name, harness, machine, workspace, started_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            agent.id.to_string(),
            agent.name,
            agent.harness,
            agent.machine.to_string(),
            agent.workspace.to_string(),
            agent.started_by.map(|id| id.to_string()),
        ],
    )?;
    Ok(())
}

pub(crate) fn agent(connection: &Connection, id: AgentId) -> Result<Option<AgentRecord>> {
    one(connection, "SELECT * FROM agents WHERE id = ?1", [id.to_string()], agent_row)
}

pub(crate) fn agents(connection: &Connection) -> Result<Vec<AgentRecord>> {
    many(connection, "SELECT * FROM agents ORDER BY id", [], agent_row)
}

pub(crate) fn agent_in(connection: &Connection, workspace: WorkspaceId) -> Result<Option<AgentRecord>> {
    one(connection, "SELECT * FROM agents WHERE workspace = ?1", [workspace.to_string()], agent_row)
}

pub(crate) fn save_session(connection: &Connection, agent: AgentId, session: &str) -> Result<()> {
    connection.execute("UPDATE agents SET session = ?2 WHERE id = ?1", [&agent.to_string(), session])?;
    Ok(())
}

pub(crate) fn turn_on(connection: &Connection, machine: MachineId, turn: TurnId) -> Result<Option<Turn>> {
    let sql = format!("{TURN} WHERE t.id = ?1 AND a.machine = ?2");
    one(connection, &sql, [turn.to_string(), machine.to_string()], turn_row)
}

pub(crate) fn turn(connection: &Connection, turn: TurnId) -> Result<Option<Turn>> {
    one(connection, "SELECT * FROM agents_turns WHERE id = ?1", [turn.to_string()], turn_row)
}

pub(crate) fn active_turn(connection: &Connection, agent: AgentId) -> Result<Option<Turn>> {
    one(
        connection,
        "SELECT * FROM agents_turns WHERE agent = ?1 AND ended = 0",
        [agent.to_string()],
        turn_row,
    )
}

pub(crate) fn active_turns_on(connection: &Connection, machine: MachineId) -> Result<Vec<Turn>> {
    let sql = format!("{TURN} WHERE a.machine = ?1 AND t.ended = 0 ORDER BY t.id");
    many(connection, &sql, [machine.to_string()], turn_row)
}

pub(crate) fn turn_started_by(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<Turn>> {
    let sql = format!("{TURN} WHERE t.start_command = ?1 AND a.machine = ?2");
    one(connection, &sql, [command.to_string(), machine.to_string()], turn_row)
}

pub(crate) fn turn_stopped_by(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<Turn>> {
    let sql = format!("{TURN} WHERE t.stop_command = ?1 AND a.machine = ?2");
    one(connection, &sql, [command.to_string(), machine.to_string()], turn_row)
}

pub(crate) fn save_turn(connection: &Connection, turn: &Turn) -> Result<()> {
    let failure = turn.failure.as_ref();
    connection.execute(
        "INSERT INTO agents_turns (id, agent, message, state, ended, confirmed, failure_code, failure_message)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (id) DO UPDATE SET state = excluded.state, ended = excluded.ended,
         confirmed = excluded.confirmed, failure_code = excluded.failure_code,
         failure_message = excluded.failure_message",
        params![
            turn.id.to_string(),
            turn.agent.to_string(),
            turn.message.to_string(),
            turn.state.as_str(),
            turn.state.has_ended(),
            turn.confirmed,
            failure.map(|failure| &failure.code),
            failure.map(|failure| &failure.message),
        ],
    )?;
    Ok(())
}

pub(crate) fn set_start_command(connection: &Connection, turn: TurnId, command: CommandId) -> Result<()> {
    connection.execute(
        "UPDATE agents_turns SET start_command = ?2 WHERE id = ?1",
        [turn.to_string(), command.to_string()],
    )?;
    Ok(())
}

pub(crate) fn set_stop_command(connection: &Connection, turn: TurnId, command: CommandId) -> Result<()> {
    connection.execute(
        "UPDATE agents_turns SET stop_command = ?2 WHERE id = ?1",
        [turn.to_string(), command.to_string()],
    )?;
    Ok(())
}

pub(crate) fn add_message(connection: &Connection, message: &Message, key: Option<&str>) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_messages (id, agent, author, text, send_key, sent_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            message.id.to_string(),
            message.agent.to_string(),
            message.author.map(|id| id.to_string()),
            message.text,
            key,
            message.sent_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn message(connection: &Connection, id: EntryId) -> Result<Option<Message>> {
    one(connection, "SELECT * FROM agents_messages WHERE id = ?1", [id.to_string()], message_row)
}

pub(crate) fn message_with_key(
    connection: &Connection,
    agent: AgentId,
    key: &str,
) -> Result<Option<Message>> {
    let sql = "SELECT * FROM agents_messages WHERE agent = ?1 AND send_key = ?2";
    one(connection, sql, [&agent.to_string(), key], message_row)
}

pub(crate) fn message_sent_by(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<Message>> {
    let sql = "SELECT m.* FROM agents_messages m JOIN agents a ON a.id = m.agent
               WHERE m.command = ?1 AND a.machine = ?2";
    one(connection, sql, [command.to_string(), machine.to_string()], message_row)
}

pub(crate) fn waiting_messages(connection: &Connection, agent: AgentId) -> Result<Vec<Message>> {
    let sql = "SELECT * FROM agents_messages WHERE agent = ?1 AND state = 'waiting' ORDER BY position";
    many(connection, sql, [agent.to_string()], message_row)
}

pub(crate) fn next_in_queue(connection: &Connection, agent: AgentId) -> Result<Option<Message>> {
    let sql = "SELECT * FROM agents_messages WHERE agent = ?1 AND state = 'waiting' AND turn IS NULL
               ORDER BY position LIMIT 1";
    one(connection, sql, [agent.to_string()], message_row)
}

pub(crate) fn save_message_state(connection: &Connection, id: EntryId, state: MessageState) -> Result<()> {
    connection
        .execute("UPDATE agents_messages SET state = ?2 WHERE id = ?1", [&id.to_string(), state.as_str()])?;
    Ok(())
}

pub(crate) fn send_into(
    connection: &Connection,
    message: EntryId,
    turn: TurnId,
    command: Option<CommandId>,
) -> Result<()> {
    connection.execute(
        "UPDATE agents_messages SET turn = ?2, command = ?3 WHERE id = ?1",
        params![message.to_string(), turn.to_string(), command.map(|id| id.to_string())],
    )?;
    Ok(())
}

/// Back into the queue, at the place it had.
pub(crate) fn return_to_queue(connection: &Connection, message: EntryId) -> Result<()> {
    connection.execute(
        "UPDATE agents_messages SET turn = NULL, command = NULL WHERE id = ?1 AND state = 'waiting'",
        [message.to_string()],
    )?;
    Ok(())
}

pub(crate) fn undelivered_in(connection: &Connection, turn: TurnId) -> Result<Vec<Message>> {
    let sql = "SELECT * FROM agents_messages WHERE turn = ?1 AND state = 'waiting' ORDER BY position";
    many(connection, sql, [turn.to_string()], message_row)
}

/// False if the ID was used before.
pub(crate) fn add_question(connection: &Connection, question: &Question) -> Result<bool> {
    let added = connection.execute(
        "INSERT INTO agents_questions (id, turn, content) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
        [question.id.to_string(), question.turn.to_string(), question.content.to_string()],
    )?;
    Ok(added > 0)
}

pub(crate) fn question(connection: &Connection, id: RequestId) -> Result<Option<Question>> {
    one(connection, "SELECT * FROM agents_questions WHERE id = ?1", [id.to_string()], question_row)
}

pub(crate) fn open_questions(connection: &Connection, turn: TurnId) -> Result<Vec<Question>> {
    let sql = "SELECT * FROM agents_questions WHERE turn = ?1 AND answer IS NULL ORDER BY id";
    many(connection, sql, [turn.to_string()], question_row)
}

pub(crate) fn save_answer(connection: &Connection, id: RequestId, answer: &Value) -> Result<()> {
    connection.execute(
        "UPDATE agents_questions SET answer = ?2 WHERE id = ?1",
        [id.to_string(), answer.to_string()],
    )?;
    Ok(())
}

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
    let changed =
        connection.execute(sql, [&id.to_string(), &turn.to_string(), &content.to_string(), kind])?;
    if changed > 0 {
        connection.execute("DELETE FROM agents_entry_text WHERE entry = ?1", [id.to_string()])?;
    }
    Ok(changed > 0)
}

/// False if this turn has no such entry with text.
pub(crate) fn add_text(connection: &Connection, turn: TurnId, id: EntryId, text: &str) -> Result<bool> {
    let added = connection.execute(
        "INSERT INTO agents_entry_text (entry, text) SELECT id, ?3 FROM agents_entries
         WHERE id = ?1 AND turn = ?2 AND json_type(content, '$.text') = 'text'",
        [&id.to_string(), &turn.to_string(), text],
    )?;
    Ok(added > 0)
}

/// False if the ID was used before.
pub(crate) fn add_entry(
    connection: &Connection,
    agent: AgentId,
    turn: TurnId,
    id: EntryId,
    kind: &str,
    content: Option<&Value>,
) -> Result<bool> {
    let added = connection.execute(
        "INSERT INTO agents_entries (id, agent, turn, kind, content) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT DO NOTHING",
        params![id.to_string(), agent.to_string(), turn.to_string(), kind, content.map(Value::to_string)],
    )?;
    Ok(added > 0)
}

/// Newest first.
pub(crate) fn entries(
    connection: &Connection,
    agent: AgentId,
    before: Option<u64>,
    limit: u32,
) -> Result<Vec<Entry>> {
    let sql = "SELECT e.position, e.id, e.turn, e.kind,
               coalesce(
                   (SELECT json_set(e.content, '$.text',
                       json_extract(e.content, '$.text') || group_concat(t.text, '' ORDER BY t.position))
                    FROM agents_entry_text t WHERE t.entry = e.id HAVING count(*) > 0),
                   e.content,
                   json_object('text', m.text, 'author', m.author)
               ) AS content
               FROM agents_entries e LEFT JOIN agents_messages m ON m.id = e.id
               WHERE e.agent = ?1 AND (?2 IS NULL OR e.position < ?2) ORDER BY e.position DESC LIMIT ?3";
    many(connection, sql, params![agent.to_string(), before, limit], |row| {
        Ok(Entry {
            position: row.get("position")?,
            id: id(row, "id")?,
            turn: id(row, "turn")?,
            kind: row.get("kind")?,
            content: json(row, "content")?.unwrap_or_default(),
        })
    })
}

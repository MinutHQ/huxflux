use huxflux_kernel::{
    Account, AgentId, CommandId, ConnectionId, EntryId, MachineId, RequestId, Result, TurnId, WorkspaceId,
};
use huxflux_store::next_seq;
use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use serde_json::Value;

use crate::{
    agents_harness_store,
    agents_model::{AgentRecord, Message, MessageState, Question, Turn},
    agents_rows::{agent_row, id_row, message_row, optional_id, question_row, turn_row},
    agents_seat::Seat,
    agents_tags::is_for_worker,
    agents_usage::USAGE_LIMIT,
};

const AGENT: &str = "SELECT a.*, h.settings FROM agents a
                     JOIN agents_harnesses h ON h.agent = a.id AND h.harness = a.harness
                     AND a.deleted_at_ms IS NULL";
const TURN: &str = "SELECT t.* FROM agents_turns t JOIN agents a ON a.id = t.agent";

pub(crate) fn one<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Option<T>> {
    Ok(connection.prepare_cached(sql)?.query_row(params, read).optional()?)
}

pub(crate) fn many<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(connection.prepare_cached(sql)?.query_map(params, read)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn add_agent(connection: &Connection, created_at_ms: i64, agent: &AgentRecord) -> Result<()> {
    connection.execute(
        "INSERT INTO agents (id, name, harness, machine, workspace, started_by, name_source, connection, created_at_ms,
             account)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            agent.id.to_string(),
            agent.name,
            agent.harness,
            agent.machine.to_string(),
            agent.workspace.to_string(),
            agent.started_by.map(|id| id.to_string()),
            agent.name_source.as_str(),
            agent.connection.map(|id| id.to_string()),
            created_at_ms,
            agent.account.to_string(),
        ],
    )?;
    agents_harness_store::add(connection, agent.id, &agent.harness)?;
    agents_harness_store::save_settings(connection, agent.id, &agent.harness, &agent.settings)
}

pub(crate) fn agent(connection: &Connection, id: AgentId) -> Result<Option<AgentRecord>> {
    one(connection, &format!("{AGENT} WHERE a.id = ?1"), [id.to_string()], agent_row)
}

/// No harness can continue a session in another folder, so each of them starts anew.
pub(crate) fn move_to(connection: &Connection, id: AgentId, workspace: WorkspaceId) -> Result<()> {
    let sql = "UPDATE agents SET workspace = ?2 WHERE id = ?1";
    connection.execute(sql, [id.to_string(), workspace.to_string()])?;
    connection.execute("DELETE FROM agents_sessions WHERE agent = ?1", [id.to_string()])?;
    let sql = "UPDATE agents_harnesses SET commands = NULL, commands_seen_at_ms = NULL WHERE agent = ?1";
    connection.execute(sql, [id.to_string()])?;
    Ok(())
}

/// The same workspace, but somewhere else.
pub(crate) fn place_on(
    connection: &Connection,
    agent: &AgentRecord,
    (machine, account): (MachineId, Account),
) -> Result<()> {
    let sql = "UPDATE agents SET machine = ?2, account = ?3 WHERE id = ?1";
    connection.execute(sql, [agent.id.to_string(), machine.to_string(), account.to_string()])?;
    move_to(connection, agent.id, agent.workspace)
}

pub(crate) fn agents(connection: &Connection) -> Result<Vec<AgentRecord>> {
    many(connection, &format!("{AGENT} ORDER BY a.id"), [], agent_row)
}

pub(crate) fn agent_in(connection: &Connection, workspace: WorkspaceId) -> Result<Option<AgentRecord>> {
    one(connection, &format!("{AGENT} WHERE a.workspace = ?1"), [workspace.to_string()], agent_row)
}

/// Everything that was started for this outside agent, also by its agents.
pub(crate) fn agents_of(connection: &Connection, id: ConnectionId) -> Result<Vec<AgentId>> {
    many(connection, "SELECT id FROM agents WHERE connection = ?1 ORDER BY id", [id.to_string()], id_row)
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

pub(crate) fn newest_turn(connection: &Connection, agent: AgentId) -> Result<Option<Turn>> {
    let sql = "SELECT * FROM agents_turns WHERE agent = ?1 AND hidden = 0 AND copied = 0
               ORDER BY id DESC LIMIT 1";
    one(connection, sql, [agent.to_string()], turn_row)
}

pub(crate) fn newest_finished(connection: &Connection, agent: AgentId) -> Result<Option<TurnId>> {
    let sql =
        "SELECT * FROM agents_turns WHERE agent = ?1 AND hidden = 0 AND copied = 0 AND state = 'finished'
               ORDER BY id DESC LIMIT 1";
    Ok(one(connection, sql, [agent.to_string()], turn_row)?.map(|turn| turn.id))
}

/// The next turn, if it only goes on with what a usage limit interrupted in this one.
pub(crate) fn continued_in(connection: &Connection, agent: AgentId, turn: TurnId) -> Result<Option<Turn>> {
    let sql = "SELECT t.* FROM agents_turns t JOIN agents_messages m ON m.id = t.message
               WHERE t.id = (SELECT min(id) FROM agents_turns WHERE agent = ?1 AND id > ?2) AND m.about = ?3";
    one(connection, sql, [&agent.to_string(), &turn.to_string(), USAGE_LIMIT], turn_row)
}

/// Whether any turn was ever sent to a machine, so the agent knows of its folder.
pub(crate) fn has_worked(connection: &Connection, agent: AgentId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM agents_turns WHERE agent = ?1 AND start_command IS NOT NULL)";
    Ok(connection.query_row(sql, [agent.to_string()], |row| row.get(0))?)
}

pub(crate) fn last_turns(connection: &Connection) -> Result<Vec<Turn>> {
    // IDs sort by time.
    let sql = "SELECT t.* FROM agents a CROSS JOIN agents_turns t
               ON t.id = (SELECT max(id) FROM agents_turns WHERE agent = a.id AND hidden = 0
               AND copied = 0)
               ORDER BY t.id";
    many(connection, sql, [], turn_row)
}

pub(crate) fn active_turns_on(connection: &Connection, machine: MachineId) -> Result<Vec<Turn>> {
    let sql = format!("{TURN} WHERE a.machine = ?1 AND t.ended = 0 ORDER BY t.id");
    many(connection, &sql, [machine.to_string()], turn_row)
}

/// On all machines, also turns that wait for the user.
pub(crate) fn active_turns(connection: &Connection) -> Result<u32> {
    let sql = "SELECT count(*) FROM agents_turns WHERE ended = 0";
    Ok(connection.prepare_cached(sql)?.query_row([], |row| row.get(0))?)
}

/// When its machine last began a turn.
pub(crate) fn last_start_of(connection: &Connection, agent: AgentId) -> Result<Option<i64>> {
    let sql = "SELECT max(started_at_ms) FROM agents_turns WHERE agent = ?1 AND copied = 0";
    Ok(connection.prepare_cached(sql)?.query_row([agent.to_string()], |row| row.get(0))?)
}

/// When the last turn there ended.
pub(crate) fn last_end_on(connection: &Connection, machine: MachineId) -> Result<Option<i64>> {
    let sql = "SELECT max(t.ended_at_ms) FROM agents_turns t JOIN agents a ON a.id = t.agent
               WHERE a.machine = ?1 AND t.copied = 0";
    Ok(connection.prepare_cached(sql)?.query_row([machine.to_string()], |row| row.get(0))?)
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
        "INSERT INTO agents_turns (id, agent, message, state, ended, confirmed, failure_code, failure_message,
             started_at_ms, ended_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (id) DO UPDATE SET state = excluded.state, ended = excluded.ended,
         confirmed = excluded.confirmed, failure_code = excluded.failure_code,
         failure_message = excluded.failure_message,
         ended_at_ms = coalesce(ended_at_ms, excluded.ended_at_ms)",
        params![
            turn.id.to_string(),
            turn.agent.to_string(),
            turn.message.to_string(),
            turn.state.as_str(),
            turn.state.has_ended(),
            turn.confirmed,
            failure.map(|failure| &failure.code),
            failure.map(|failure| &failure.message),
            turn.started_at_ms,
            turn.ended_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn had_turn(connection: &Connection, agent: AgentId, from_ms: i64, to_ms: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM agents_turns WHERE agent = ?1
               AND coalesce(started_at_ms, 0) <= ?3 AND (ended = 0 OR ended_at_ms >= ?2))";
    Ok(connection
        .prepare_cached(sql)?
        .query_row(params![agent.to_string(), from_ms, to_ms], |row| row.get(0))?)
}

/// The command that last sent it to its machine.
pub(crate) fn start_of(connection: &Connection, turn: TurnId) -> Result<Option<CommandId>> {
    let sql = "SELECT start_command FROM agents_turns WHERE id = ?1";
    Ok(one(connection, sql, [turn.to_string()], |row| optional_id(row, "start_command"))?.flatten())
}

pub(crate) fn set_start(
    connection: &Connection,
    turn: TurnId,
    command: CommandId,
    seat: &Seat,
    handover: bool,
) -> Result<()> {
    connection.execute(
        "UPDATE agents_turns SET start_command = ?2, harness = ?3, handover = ?4, account = ?5 WHERE id = ?1",
        params![turn.to_string(), command.to_string(), seat.harness, handover, seat.account.to_string()],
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
        "INSERT INTO agents_messages (id, agent, author, approval, about, text, files, send_key, sent_at_ms, connection,
             is_command, sender, tags, to_worker, held, reply_to)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            message.id.to_string(),
            message.agent.to_string(),
            message.author.worker().map(|id| id.to_string()),
            message.approval.map(|id| id.to_string()),
            message.about,
            message.text,
            serde_json::to_string(&message.files)?,
            key,
            message.sent_at_ms,
            message.author.bot().map(|bot| bot.id.to_string()),
            message.command,
            serde_json::to_string(&message.author)?,
            serde_json::to_string(&message.tags)?,
            is_for_worker(&message.tags),
            message.held,
            message.reply_to.as_ref().map(serde_json::to_string).transpose()?,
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

pub(crate) fn user_message(connection: &Connection, agent: AgentId, words: &str) -> Result<Option<Message>> {
    let sql = "SELECT * FROM agents_messages WHERE agent = ?1 AND instr(text, ?2) > 0
               AND sender ->> '$.kind' = 'user' AND to_worker = 1 AND author IS NULL AND approval IS NULL AND about IS NULL AND connection IS NULL AND state = 'delivered'
               AND turn NOT IN (SELECT id FROM agents_turns WHERE agent = ?1 AND (hidden = 1 OR copied = 1))
               ORDER BY position DESC LIMIT 1";
    one(connection, sql, [&agent.to_string(), words], message_row)
}

pub(crate) fn next_in_queue(connection: &Connection, agent: AgentId) -> Result<Option<Message>> {
    let sql =
        "SELECT * FROM agents_messages WHERE agent = ?1 AND state = 'waiting' AND turn IS NULL AND held = 0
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

/// False if the ID was used before. Call it before the event that announces the question.
pub(crate) fn add_question(connection: &Connection, question: &Question) -> Result<bool> {
    let added = connection.execute(
        "INSERT INTO agents_questions (id, turn, content, seq) VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
        params![
            question.id.to_string(),
            question.turn.to_string(),
            question.content.to_string(),
            next_seq(connection)?,
        ],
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

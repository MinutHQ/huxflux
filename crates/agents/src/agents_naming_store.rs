use huxflux_kernel::{AgentId, CommandId, EntryId, MachineId, Result, TurnId};
use huxflux_protocol::Failure;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    agents_model::Message,
    agents_naming::{NameSource, Naming, NamingUse},
    agents_rows::{id, parsed},
};

pub(crate) fn naming(connection: &Connection) -> Result<Naming> {
    let sql = "SELECT naming FROM agents_naming";
    let saved = connection.prepare_cached(sql)?.query_row([], |row| parsed(row, "naming")).optional()?;
    Ok(saved.flatten().unwrap_or_default())
}

pub(crate) fn save_naming(connection: &Connection, naming: &Naming) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO agents_naming (id, naming) VALUES (1, ?1)";
    connection.execute(sql, [serde_json::to_string(naming)?])?;
    Ok(())
}

pub(crate) fn save_name(connection: &Connection, id: AgentId, name: &str, source: NameSource) -> Result<()> {
    let sql = "UPDATE agents SET name = ?2, name_source = ?3 WHERE id = ?1";
    connection.execute(sql, [&id.to_string(), name, source.as_str()])?;
    Ok(())
}

pub(crate) fn add_request(connection: &Connection, agent: AgentId, command: CommandId) -> Result<()> {
    let sql = "INSERT INTO agents_name_requests (agent, command) VALUES (?1, ?2)";
    connection.execute(sql, [agent.to_string(), command.to_string()])?;
    Ok(())
}

/// Whose name this command asked for, and whether nobody has asked again since.
pub(crate) fn asked_by(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<(AgentId, bool)>> {
    let sql =
        "SELECT r.agent, r.position = (SELECT max(position) FROM agents_name_requests WHERE agent = r.agent)
               AS is_last FROM agents_name_requests r JOIN agents a ON a.id = r.agent
               WHERE r.command = ?1 AND a.machine = ?2";
    let found = connection
        .prepare_cached(sql)?
        .query_row([command.to_string(), machine.to_string()], |row| {
            Ok((id(row, "agent")?, row.get("is_last")?))
        })
        .optional()?;
    Ok(found)
}

pub(crate) fn save_result(
    connection: &Connection,
    command: CommandId,
    tokens: u64,
    failure: Option<&Failure>,
) -> Result<()> {
    let failure = failure.map(serde_json::to_string).transpose()?;
    let sql = "UPDATE agents_name_requests SET tokens = ?2, failure = ?3 WHERE command = ?1";
    connection.execute(sql, params![command.to_string(), tokens, failure])?;
    Ok(())
}

pub(crate) fn used(connection: &Connection, agent: AgentId) -> Result<NamingUse> {
    let sql = "SELECT count(*) AS requests, coalesce(sum(tokens), 0) AS tokens,
               (SELECT failure FROM agents_name_requests WHERE agent = ?1 ORDER BY position DESC LIMIT 1)
               AS failure FROM agents_name_requests WHERE agent = ?1";
    let used = connection.prepare_cached(sql)?.query_row([agent.to_string()], |row| {
        Ok(NamingUse {
            requests: row.get("requests")?,
            tokens: row.get("tokens")?,
            failure: parsed(row, "failure")?,
        })
    })?;
    Ok(used)
}

/// Whether it is the first that says what to do.
pub(crate) fn is_first(connection: &Connection, message: &Message) -> Result<bool> {
    if message.approval.is_some() || message.about.is_some() {
        return Ok(false);
    }
    let sql = "SELECT 1 FROM agents_messages WHERE agent = ?1 AND id <> ?2 AND to_worker = 1
               AND approval IS NULL AND about IS NULL";
    let others = [message.agent.to_string(), message.id.to_string()];
    Ok(!connection.prepare_cached(sql)?.exists(others)?)
}

/// The newest message that is neither an answer to a request nor news from the hub, in this turn or in all.
pub(crate) fn last_instruction(
    connection: &Connection,
    agent: AgentId,
    turn: Option<TurnId>,
) -> Result<Option<EntryId>> {
    let sql = "SELECT id FROM agents_messages WHERE agent = ?1 AND (?2 IS NULL OR turn = ?2)
               AND to_worker = 1 AND approval IS NULL AND about IS NULL AND state <> 'cancelled' ORDER BY position DESC LIMIT 1";
    let found = connection
        .prepare_cached(sql)?
        .query_row(params![agent.to_string(), turn.map(|turn| turn.to_string())], |row| id(row, "id"))
        .optional()?;
    Ok(found)
}

/// The last thing that the agent said in this turn.
pub(crate) fn reply_in(connection: &Connection, turn: TurnId) -> Result<Option<String>> {
    let sql = "SELECT json_extract(e.content, '$.text') || coalesce((SELECT group_concat(t.text, '' ORDER BY
               t.position) FROM agents_entry_text t WHERE t.entry = e.id), '') FROM agents_entries e
               WHERE e.turn = ?1 AND e.kind = 'text' ORDER BY e.position DESC LIMIT 1";
    let found = connection
        .prepare_cached(sql)?
        .query_row([turn.to_string()], |row| row.get::<_, Option<String>>(0))
        .optional()?;
    Ok(found.flatten())
}

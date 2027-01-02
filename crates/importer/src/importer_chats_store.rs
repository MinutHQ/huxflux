use std::collections::BTreeSet;

use huxflux_kernel::{AgentId, Error, MachineId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::importer_chats_model::{ChatImport, ChatState, ImportedChat, LeftOutChats, WhichImported};

const MOST_LISTED: u32 = 500;
/// The chat is empty or gone, or its harness can't repeat any.
const FINAL: [&str; 3] = ["empty_chat", "session_lost", "not_supported"];

pub(crate) fn find(connection: &Connection, harness: &str, session: &str) -> Result<Option<ImportedChat>> {
    let sql = "SELECT * FROM importer_chats WHERE harness = ?1 AND session = ?2";
    Ok(connection.prepare_cached(sql)?.query_row([harness, session], chat_row).optional()?)
}

/// The newest first.
pub(crate) fn chats(connection: &Connection, which: &WhichImported) -> Result<Vec<ImportedChat>> {
    let sql = "SELECT * FROM importer_chats
               WHERE (?1 IS NULL OR import = ?1) AND (?2 IS NULL OR state = ?2) AND position < ?3
               ORDER BY position DESC LIMIT ?4";
    let WhichImported { import, state, before, limit } = which;
    let limit = limit.unwrap_or(MOST_LISTED).min(MOST_LISTED);
    let before = before.and_then(|before| i64::try_from(before).ok()).unwrap_or(i64::MAX);
    let which = params![import.map(|id| id.to_string()), state.map(ChatState::as_str), before, limit];
    let mut query = connection.prepare_cached(sql)?;
    Ok(query.query_map(which, chat_row)?.collect::<rusqlite::Result<_>>()?)
}

/// The newest first.
pub(crate) fn imports(connection: &Connection) -> Result<Vec<ChatImport>> {
    let sql = "SELECT import, min(asked_at_ms) AS asked_at_ms, sum(state = 'waiting') AS waiting,
               sum(state = 'done') AS done, sum(state = 'failed') AS failed
               FROM importer_chats WHERE import IS NOT NULL GROUP BY import ORDER BY asked_at_ms DESC, import DESC";
    let row = |row: &Row<'_>| {
        Ok(ChatImport {
            id: row.get::<_, String>("import")?.parse().map_err(|_| wrong("not an import"))?,
            asked_at_ms: row.get("asked_at_ms")?,
            waiting: row.get("waiting")?,
            done: row.get("done")?,
            failed: row.get("failed")?,
        })
    };
    let mut query = connection.prepare_cached(sql)?;
    Ok(query.query_map([], row)?.collect::<rusqlite::Result<_>>()?)
}

/// In the order in which they were picked, without those of these machines.
pub(crate) fn next_waiting(
    connection: &Connection,
    without: &BTreeSet<MachineId>,
) -> Result<Option<ImportedChat>> {
    let sql = "SELECT * FROM importer_chats WHERE state = 'waiting' ORDER BY position";
    let mut query = connection.prepare_cached(sql)?;
    for chat in query.query_map([], chat_row)? {
        let chat = chat?;
        if !without.contains(&chat.machine) {
            return Ok(Some(chat));
        }
    }
    Ok(None)
}

/// Returns those that were removed. One that is done stays.
pub(crate) fn remove(connection: &Connection, which: &LeftOutChats) -> Result<Vec<ImportedChat>> {
    let sql = "DELETE FROM importer_chats
               WHERE state <> 'done' AND (?1 IS NULL OR import = ?1) AND (?2 IS NULL OR state = ?2)
               AND (?3 IS NULL OR session = ?3) AND (?4 IS NULL OR harness = ?4) RETURNING *";
    let LeftOutChats { import, state, session, harness } = which;
    let which = params![import.map(|id| id.to_string()), state.map(ChatState::as_str), session, harness];
    let mut query = connection.prepare_cached(sql)?;
    Ok(query.query_map(which, chat_row)?.collect::<rusqlite::Result<_>>()?)
}

/// Takes the place of an earlier attempt.
pub(crate) fn save(connection: &Connection, chat: &ImportedChat) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO importer_chats (harness, session, machine, account, folder, title,
               changed_at_ms, stay, state, problem, agent, asked_at_ms, import)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)";
    connection.prepare_cached(sql)?.execute(params![
        chat.harness,
        chat.session,
        chat.machine.to_string(),
        chat.account.to_string(),
        chat.folder,
        chat.title,
        chat.changed_at_ms,
        chat.stay,
        chat.state.as_str(),
        chat.problem,
        chat.agent.map(|agent| agent.to_string()),
        chat.asked_at_ms,
        chat.import.map(|id| id.to_string()),
    ])?;
    Ok(())
}

pub(crate) fn done(connection: &Connection, harness: &str, session: &str, agent: AgentId) -> Result<()> {
    let sql = "UPDATE importer_chats SET state = ?3, agent = ?4, problem = NULL, code = NULL
               WHERE harness = ?1 AND session = ?2";
    let agent = agent.to_string();
    connection.prepare_cached(sql)?.execute([harness, session, ChatState::Done.as_str(), &agent])?;
    Ok(())
}

pub(crate) fn failed(connection: &Connection, harness: &str, session: &str, why: &Error) -> Result<()> {
    let sql = "UPDATE importer_chats SET state = ?3, problem = ?4, code = ?5
               WHERE harness = ?1 AND session = ?2";
    let state = ChatState::Failed.as_str();
    connection.prepare_cached(sql)?.execute([harness, session, state, why.message(), why.code()])?;
    Ok(())
}

fn wrong(what: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, what.into())
}

fn chat_row(row: &Row<'_>) -> rusqlite::Result<ImportedChat> {
    let text = |name| row.get::<_, String>(name);
    let import: Option<String> = row.get("import")?;
    let (state, agent) = (text("state")?, row.get::<_, Option<String>>("agent")?);
    let state = ChatState::ALL.into_iter().find(|known| known.as_str() == state);
    let (state, code) = (state.ok_or_else(|| wrong("not a state"))?, row.get::<_, Option<String>>("code")?);
    Ok(ImportedChat {
        import: import.map(|id| id.parse().map_err(|_| wrong("not an import"))).transpose()?,
        position: row.get("position")?,
        machine: text("machine")?.parse().map_err(|_| wrong("not a machine"))?,
        harness: text("harness")?,
        account: text("account")?.parse().map_err(|_| wrong("not an account"))?,
        session: text("session")?,
        title: row.get("title")?,
        folder: text("folder")?,
        changed_at_ms: row.get("changed_at_ms")?,
        stay: row.get("stay")?,
        can_try_again: state == ChatState::Failed
            && !code.as_deref().is_some_and(|code| FINAL.contains(&code)),
        state,
        problem: row.get("problem")?,
        code,
        agent: agent.map(|agent| agent.parse().map_err(|_| wrong("not an agent"))).transpose()?,
        asked_at_ms: row.get("asked_at_ms")?,
    })
}

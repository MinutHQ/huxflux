use huxflux_kernel::{AgentId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::importer_chats_model::{ChatState, ImportedChat, WaitingChat};

/// Older ones are still known, but not listed.
const LISTED: u32 = 500;

pub(crate) fn find(connection: &Connection, harness: &str, session: &str) -> Result<Option<ImportedChat>> {
    let sql = "SELECT * FROM importer_chats WHERE harness = ?1 AND session = ?2";
    Ok(connection.prepare_cached(sql)?.query_row([harness, session], chat_row).optional()?)
}

/// The newest first.
pub(crate) fn chats(connection: &Connection) -> Result<Vec<ImportedChat>> {
    let sql = "SELECT * FROM importer_chats ORDER BY position DESC LIMIT ?1";
    let mut query = connection.prepare_cached(sql)?;
    Ok(query.query_map([LISTED], chat_row)?.collect::<rusqlite::Result<_>>()?)
}

/// In the order in which they were picked.
pub(crate) fn waiting(connection: &Connection) -> Result<Vec<WaitingChat>> {
    let sql = "SELECT * FROM importer_chats WHERE state = ?1 ORDER BY position";
    let row = |row: &Row<'_>| {
        let (stay, changed_at_ms) = (row.get("stay")?, row.get("changed_at_ms")?);
        Ok(WaitingChat { chat: chat_row(row)?, stay, changed_at_ms })
    };
    let mut query = connection.prepare_cached(sql)?;
    Ok(query.query_map([ChatState::Waiting.as_str()], row)?.collect::<rusqlite::Result<_>>()?)
}

/// Takes the place of an earlier attempt.
pub(crate) fn save(connection: &Connection, new: &WaitingChat) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO importer_chats (harness, session, machine, account, folder, title,
               changed_at_ms, stay, state, problem, agent, asked_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)";
    let WaitingChat { chat, stay, changed_at_ms } = new;
    connection.prepare_cached(sql)?.execute(params![
        chat.harness,
        chat.session,
        chat.machine.to_string(),
        chat.account.to_string(),
        chat.folder,
        chat.title,
        changed_at_ms,
        stay,
        chat.state.as_str(),
        chat.problem,
        chat.agent.map(|agent| agent.to_string()),
        chat.asked_at_ms,
    ])?;
    Ok(())
}

pub(crate) fn done(connection: &Connection, harness: &str, session: &str, agent: AgentId) -> Result<()> {
    let sql = "UPDATE importer_chats SET state = ?3, agent = ?4, problem = NULL
               WHERE harness = ?1 AND session = ?2";
    let agent = agent.to_string();
    connection.prepare_cached(sql)?.execute([harness, session, ChatState::Done.as_str(), &agent])?;
    Ok(())
}

pub(crate) fn failed(connection: &Connection, harness: &str, session: &str, problem: &str) -> Result<()> {
    let sql = "UPDATE importer_chats SET state = ?3, problem = ?4 WHERE harness = ?1 AND session = ?2";
    connection.prepare_cached(sql)?.execute([harness, session, ChatState::Failed.as_str(), problem])?;
    Ok(())
}

fn chat_row(row: &Row<'_>) -> rusqlite::Result<ImportedChat> {
    let wrong = |what: &str| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, what.into());
    let text = |name| row.get::<_, String>(name);
    let (state, agent) = (text("state")?, row.get::<_, Option<String>>("agent")?);
    Ok(ImportedChat {
        machine: text("machine")?.parse().map_err(|_| wrong("not a machine"))?,
        harness: text("harness")?,
        account: text("account")?.parse().map_err(|_| wrong("not an account"))?,
        session: text("session")?,
        title: row.get("title")?,
        folder: text("folder")?,
        state: (ChatState::ALL.into_iter())
            .find(|known| known.as_str() == state)
            .ok_or_else(|| wrong("not a state"))?,
        problem: row.get("problem")?,
        agent: agent.map(|agent| agent.parse().map_err(|_| wrong("not an agent"))).transpose()?,
        asked_at_ms: row.get("asked_at_ms")?,
    })
}

//! Reads a copy of the earlier database. Its values can have any type, and rows can point to what is gone.

use std::collections::HashMap;

use huxflux_kernel::Result;
use rusqlite::{Connection, OptionalExtension, Row, types::ValueRef};

use crate::{
    importer_plan::{EarlierAgent, EarlierRepository},
    importer_talk::{Call, Message, time},
    importer_tasks::{EarlierTask, Note},
};

/// Missing if it is another program's database.
pub(crate) fn version(connection: &Connection) -> Result<Option<i64>> {
    let sql = "SELECT count(*) FROM sqlite_schema WHERE type = 'table'
               AND name IN ('schema_version', 'repos', 'agents', 'messages', 'tool_calls', 'tasks')";
    let tables: u32 = connection.prepare(sql)?.query_row([], |row| row.get(0))?;
    if tables < 6 {
        return Ok(None);
    }
    let sql = "SELECT version FROM schema_version";
    let found = connection.prepare(sql)?.query_row([], |row| number(row, "version")).optional()?;
    Ok(found.flatten())
}

pub(crate) fn repositories(connection: &Connection) -> Result<Vec<EarlierRepository>> {
    all(connection, "SELECT * FROM repos ORDER BY created_at, rowid", |row| {
        Ok(EarlierRepository {
            id: words(row, "id")?,
            name: words(row, "name")?,
            folder: words(row, "path")?,
            worktrees: words(row, "workspaces_path")?,
            base: text(row, "branch_from")?,
            remote: text(row, "remote")?,
            prefix: text(row, "branch_prefix")?,
            setup: text(row, "setup_script")?,
            is_plain: text(row, "type")?.as_deref() == Some("folder"),
        })
    })
}

/// Parents are made first, because they were.
pub(crate) fn agents(connection: &Connection) -> Result<Vec<EarlierAgent>> {
    let sql = "SELECT * FROM agents WHERE deleted_at IS NULL ORDER BY created_at, rowid";
    all(connection, sql, |row| {
        let status = words(row, "status")?;
        Ok(EarlierAgent {
            id: words(row, "id")?,
            repository: text(row, "repo_id")?,
            title: words(row, "title")?,
            is_finished: matches!(status.as_str(), "done" | "cancelled"),
            line: text(row, "branch")?,
            base: text(row, "base_branch")?,
            place: words(row, "location")?,
            in_repository: number(row, "no_worktree")?.is_some_and(|flag| flag != 0),
            provider: words(row, "provider")?,
            session: text(row, "session_id")?,
            pull: text(row, "pr")?,
            started_by: text(row, "parent_agent_id")?,
            shares_with: text(row, "thread_parent_id")?,
            created_at_ms: time(text(row, "created_at")?.as_deref()),
            updated_at_ms: time(text(row, "updated_at")?.as_deref()),
        })
    })
}

/// With what each task depends on, who worked on it, and what was said about it.
pub(crate) fn tasks(connection: &Connection) -> Result<Vec<EarlierTask>> {
    let pairs = |sql| all(connection, sql, |row| Ok((words(row, "task")?, words(row, "other")?)));
    let mut depends = grouped(pairs(
        "SELECT task_id AS task, depends_on_task_id AS other FROM task_dependencies ORDER BY rowid",
    )?);
    let mut workers = grouped(pairs(
        "SELECT t.task_id AS task, a.title AS other FROM task_agents t JOIN agents a ON a.id = t.agent_id
         ORDER BY t.rowid",
    )?);
    let notes = all(connection, "SELECT * FROM task_comments ORDER BY created_at, rowid", |row| {
        let note = Note {
            by_user: text(row, "role")?.as_deref() == Some("user"),
            author: words(row, "author")?,
            text: words(row, "content")?,
            at: words(row, "created_at")?,
        };
        Ok((words(row, "task_id")?, note))
    })?;
    let mut notes = grouped(notes);
    let mut tasks = all(connection, "SELECT * FROM tasks ORDER BY created_at, rowid", |row| {
        let details = ["jira_key", "status", "priority", "assignee", "sprint_name"];
        let details = details.map(|column| Ok((column, text(row, column)?)));
        Ok(EarlierTask {
            id: words(row, "id")?,
            title: words(row, "title")?,
            text: words(row, "description")?,
            parent: text(row, "parent_id")?,
            repository: text(row, "repo_id")?,
            details: details.into_iter().collect::<rusqlite::Result<_>>()?,
            ..EarlierTask::default()
        })
    })?;
    for task in &mut tasks {
        task.depends_on = depends.remove(&task.id).unwrap_or_default();
        task.workers = workers.remove(&task.id).unwrap_or_default();
        task.notes = notes.remove(&task.id).unwrap_or_default();
    }
    Ok(tasks)
}

/// The order and the plus sign keep `SQLite` from reading all calls that have no parent, for every conversation.
const CALLS: &str = "SELECT t.* FROM messages m CROSS JOIN tool_calls t ON t.message_id = m.id
    WHERE m.agent_id = ?1 AND +t.parent_id IS NULL ORDER BY t.order_idx, t.rowid";

/// The whole conversation, in the order in which it was saved.
pub(crate) fn messages(connection: &Connection, agent: &str) -> Result<Vec<Message>> {
    let calls = with(connection, CALLS, agent, |row| {
        let call = Call {
            tool: words(row, "tool")?,
            input: words(row, "args")?,
            result: text(row, "result")?,
            output: text(row, "output_text")?,
            before: words(row, "preceding_text")?,
        };
        Ok((words(row, "message_id")?, call))
    })?;
    let mut calls = grouped(calls);
    let sql = "SELECT * FROM messages WHERE agent_id = ?1 ORDER BY rowid";
    with(connection, sql, agent, |row| {
        Ok(Message {
            by_user: text(row, "role")?.as_deref() == Some("user"),
            text: words(row, "content")?,
            thinking: words(row, "thinking")?,
            at_ms: time(text(row, "created_at")?.as_deref()),
            sender: text(row, "sender")?,
            in_turn: number(row, "injected")?.is_some_and(|flag| flag != 0),
            files: words(row, "shared_files")?,
            calls: calls.remove(&words(row, "id")?).unwrap_or_default(),
        })
    })
}

/// How much the harness's session held after the last answer, and how much fits.
pub(crate) fn context(connection: &Connection, agent: &str) -> Result<Option<(u64, u64)>> {
    let sql = "SELECT context_tokens, context_window FROM messages WHERE agent_id = ?1
               AND context_tokens > 0 AND context_window > 0 ORDER BY created_at DESC, rowid DESC LIMIT 1";
    let found = connection
        .prepare_cached(sql)?
        .query_row([agent], |row| Ok((number(row, "context_tokens")?, number(row, "context_window")?)))
        .optional()?;
    let count = |number: Option<i64>| u64::try_from(number?).ok();
    Ok(found.and_then(|(tokens, size)| count(tokens).zip(count(size))))
}

/// So many messages in each conversation.
pub(crate) fn sizes(connection: &Connection) -> Result<HashMap<String, u64>> {
    let rows =
        all(connection, "SELECT agent_id, count(*) AS messages FROM messages GROUP BY agent_id", |row| {
            Ok((words(row, "agent_id")?, row.get("messages")?))
        })?;
    Ok(rows.into_iter().collect())
}

/// Counts the rows that `from` names. Tables of older versions may be missing, and then there are none.
pub(crate) fn count(connection: &Connection, from: &str) -> Result<u64> {
    let table = from.split_whitespace().next().unwrap_or_default();
    let sql = "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1";
    if !connection.prepare_cached(sql)?.exists([table])? {
        return Ok(0);
    }
    Ok(connection.prepare(&format!("SELECT count(*) FROM {from}"))?.query_row([], |row| row.get(0))?)
}

fn all<T>(
    connection: &Connection,
    sql: &str,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(connection.prepare(sql)?.query_map([], read)?.collect::<rusqlite::Result<_>>()?)
}

fn with<T>(
    connection: &Connection,
    sql: &str,
    id: &str,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(connection.prepare_cached(sql)?.query_map([id], read)?.collect::<rusqlite::Result<_>>()?)
}

fn grouped<T>(pairs: Vec<(String, T)>) -> HashMap<String, Vec<T>> {
    let mut groups: HashMap<String, Vec<T>> = HashMap::new();
    for (key, value) in pairs {
        groups.entry(key).or_default().push(value);
    }
    groups
}

fn text(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<String>> {
    let text = match row.get_ref(column)? {
        ValueRef::Null => return Ok(None),
        ValueRef::Integer(number) => number.to_string(),
        ValueRef::Real(number) => number.to_string(),
        // Programs that get this text would end it at a zero.
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => String::from_utf8_lossy(bytes).replace('\0', ""),
    };
    Ok(Some(text).filter(|text| !text.trim().is_empty()))
}

fn words(row: &Row<'_>, column: &str) -> rusqlite::Result<String> {
    Ok(text(row, column)?.unwrap_or_default())
}

fn number(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<i64>> {
    Ok(match row.get_ref(column)? {
        ValueRef::Integer(number) => Some(number),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok().and_then(|text| text.trim().parse().ok()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_found_by_their_message() {
        let connection = Connection::open_in_memory().unwrap();
        let schema = "CREATE TABLE messages (id TEXT PRIMARY KEY, agent_id TEXT);
            CREATE TABLE tool_calls (id TEXT PRIMARY KEY, message_id TEXT, parent_id TEXT, order_idx INTEGER);
            CREATE INDEX of_agent ON messages (agent_id);
            CREATE INDEX of_message ON tool_calls (message_id);
            CREATE INDEX of_parent ON tool_calls (parent_id);";
        connection.execute_batch(schema).unwrap();
        let plan = with(&connection, &format!("EXPLAIN QUERY PLAN {CALLS}"), "a", |row| words(row, "detail"));
        let plan = plan.unwrap().join(", ");
        assert!(plan.contains("of_agent") && plan.contains("of_message"), "{plan}");
    }
}

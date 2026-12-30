use huxflux_kernel::Result;
use rusqlite::Connection;

use crate::{
    tasks_choice::{Confirmed, Undecided},
    tasks_issue::TaskIssue,
    tasks_model::TaskRecord,
    tasks_store::{TASK, many, task_row},
};

/// Newer choices say more about the next one.
const NEWEST: u32 = 500;

/// Tasks for which the hub still has to look for a repository, oldest first.
pub(crate) fn undecided(connection: &Connection) -> Result<Vec<Undecided>> {
    let sql = format!(
        "{TASK} WHERE t.stage = 'open' AND json_extract(t.choice, '$.state') = 'waiting' ORDER BY t.number"
    );
    let of = |TaskRecord { id, project, fields, issue, .. }| Undecided {
        task: id,
        project,
        title: fields.title,
        text: fields.text,
        is_from_outside: issue.as_ref().is_some_and(|issue| issue.wrote_text),
        issue: issue.map(|issue| issue.key),
    };
    // Without its text there is nothing to go by.
    let is_read = |task: &TaskRecord| !task.issue.as_ref().is_some_and(TaskIssue::is_unread);
    Ok(many(connection, &sql, [], task_row)?.into_iter().filter(is_read).map(of).collect())
}

/// What the user chose for other tasks, newest first.
pub(crate) fn confirmed_repositories(connection: &Connection) -> Result<Vec<Confirmed>> {
    let sql =
        format!("{TASK} WHERE json_extract(t.choice, '$.state') = 'by_user' ORDER BY t.number DESC LIMIT ?1");
    let of = |TaskRecord { fields, issue, .. }| {
        let issue = issue.map(|issue| issue.key);
        Some(Confirmed { repository: fields.repository?, title: fields.title, text: fields.text, issue })
    };
    Ok(many(connection, &sql, [NEWEST], task_row)?.into_iter().filter_map(of).collect())
}

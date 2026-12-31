use huxflux_kernel::Result;
use rusqlite::Connection;

use crate::{
    tasks_choice::{Confirmed, Undecided},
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
    let of = |TaskRecord { id, project, fields, .. }| Undecided {
        task: id,
        project,
        title: fields.title,
        text: fields.text,
        link: fields.link,
    };
    Ok(many(connection, &sql, [], task_row)?.into_iter().map(of).collect())
}

/// What the user chose for other tasks, newest first.
pub(crate) fn confirmed_repositories(connection: &Connection) -> Result<Vec<Confirmed>> {
    let sql =
        format!("{TASK} WHERE json_extract(t.choice, '$.state') = 'by_user' ORDER BY t.number DESC LIMIT ?1");
    let of = |TaskRecord { fields, .. }| {
        Some(Confirmed {
            repository: fields.repository?,
            title: fields.title,
            text: fields.text,
            link: fields.link,
        })
    };
    Ok(many(connection, &sql, [NEWEST], task_row)?.into_iter().filter_map(of).collect())
}

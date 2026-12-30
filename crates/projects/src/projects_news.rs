//! What the leader is told, and when. Several things together, and only if one of them is worth a turn.

use std::fmt::Write as _;

use huxflux_agents::{Activity, agent, busy_workers, check_room, tell_agent};
use huxflux_kernel::Result;
use huxflux_store::Tx;
use huxflux_tasks::{Filter, Task, TaskState, tasks};
use rusqlite::Connection;

use crate::{
    projects_merging::waits_for_merge,
    projects_model::{ProjectMergeState, ProjectRecord},
    projects_store::{self, Urgency},
};

/// The start of a worker's answer. The rest is in its conversation.
const LONGEST_QUOTE: usize = 1500;

/// Sends what is waiting, unless the leader works or the project doesn't. It then goes out later.
pub(crate) fn tell_leader(tx: &mut Tx<'_>, project: &ProjectRecord) -> Result<()> {
    if !project.state.is_open() {
        return Ok(());
    }
    let leader = agent(tx.connection(), project.leader)?;
    if leader.activity != Activity::Idle || leader.waiting_messages > 0 {
        return Ok(());
    }
    let news = projects_store::unsent_news(tx.connection(), project.id)?;
    let has = |urgency| news.iter().any(|one| one.urgency == urgency);
    let is_time = has(Urgency::Now) || has(Urgency::IfUseful) && can_do_something(tx.connection(), project)?;
    if !is_time {
        return Ok(());
    }
    let mut text = match news.as_slice() {
        [one] => one.text.clone(),
        several => {
            let mut text = "News from the project:".to_owned();
            for one in several {
                write!(text, "\n- {}", one.text).ok();
            }
            text
        }
    };
    text.push_str(&what_is_left(tx.connection(), project)?);
    match tell_agent(tx, project.leader, format!("project:{}", project.id), text)? {
        Some(message) => projects_store::news_sent(tx.connection(), &news, message),
        // It is gone. The next leader gets this.
        None => Ok(()),
    }
}

/// Without this, the leader could only answer that it waits.
fn can_do_something(connection: &Connection, project: &ProjectRecord) -> Result<bool> {
    let has_room = check_room(connection, Some(project.id), None).is_ok();
    Ok(has_room && !ready(connection, project)?.is_empty() || !is_going_on(connection, project)?)
}

/// Whether more news comes by itself. A worker that waits for the user can take days.
fn is_going_on(connection: &Connection, project: &ProjectRecord) -> Result<bool> {
    let merges = projects_store::open_merges(connection, project.id)?;
    if merges.iter().any(|record| record.merge.state == ProjectMergeState::Merging) {
        return Ok(true);
    }
    let is_checked = |task: &Task| task.state == TaskState::Checking && task.needs_attention.is_none();
    if open_tasks(connection, project)?.iter().any(is_checked) {
        return Ok(true);
    }
    for worker in busy_workers(connection, project.id)? {
        use Activity::{GoingBack, Queued, Starting, Stopping, Working};
        let activity = agent(connection, worker)?.activity;
        if matches!(activity, Queued | Starting | Working | Stopping | GoingBack) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn open_tasks(connection: &Connection, project: &ProjectRecord) -> Result<Vec<Task>> {
    tasks(connection, &Filter { project: Some(project.id), ..Filter::default() })
}

/// The numbers of the tasks that a worker could start with.
fn ready(connection: &Connection, project: &ProjectRecord) -> Result<Vec<String>> {
    let mut ready = Vec::new();
    for task in open_tasks(connection, project)? {
        if task.state == TaskState::Ready && !waits_for_merge(connection, project.id, &task)? {
            ready.push(format!("#{}", task.number));
        }
    }
    Ok(ready)
}

/// Saves the leader a call to find out.
fn what_is_left(connection: &Connection, project: &ProjectRecord) -> Result<String> {
    if project.workers.is_none() {
        return Ok(String::new());
    }
    let ready = ready(connection, project)?;
    let is_quiet = open_tasks(connection, project)?.is_empty()
        && busy_workers(connection, project.id)?.is_empty()
        && projects_store::open_merges(connection, project.id)?.is_empty();
    Ok(if !ready.is_empty() {
        format!("\n\nReady to start: {}.", ready.join(", "))
    } else if is_quiet {
        "\n\nNothing else is planned or running.".into()
    } else {
        String::new()
    })
}

pub(crate) fn quote(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(LONGEST_QUOTE) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or(text)),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_is_cut_between_letters() {
        assert_eq!(quote(" done \n"), "done");
        let long = "ä".repeat(LONGEST_QUOTE + 1);
        assert_eq!(quote(&long).chars().count(), LONGEST_QUOTE + 1);
        assert!(quote(&long).ends_with("ä…"));
    }
}

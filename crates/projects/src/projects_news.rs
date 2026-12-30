//! What the leader is told, and when. Several things together, and only if one of them is worth a turn.

use std::fmt::Write as _;

use huxflux_agents::{Activity, agent, busy_workers, tell_agent};
use huxflux_kernel::Result;
use huxflux_store::Tx;
use huxflux_tasks::{Filter, TaskState, tasks};
use rusqlite::Connection;

use crate::{projects_merging::waits_for_merge, projects_model::ProjectRecord, projects_store};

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
    if !news.iter().any(|one| one.wakes) {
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

/// Saves the leader a call to find out.
fn what_is_left(connection: &Connection, project: &ProjectRecord) -> Result<String> {
    if project.workers.is_none() {
        return Ok(String::new());
    }
    let open = tasks(connection, &Filter { project: Some(project.id), ..Filter::default() })?;
    let mut ready = Vec::new();
    for task in open.iter().filter(|task| task.state == TaskState::Ready) {
        if !waits_for_merge(connection, project.id, task)? {
            ready.push(format!("#{}", task.number));
        }
    }
    let is_quiet = open.is_empty()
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

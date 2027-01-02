//! When the user should look at what a project has done. Only the user closes it.

use huxflux_agents::{Activity, TurnState, agent, busy_workers, turn_result, waiting_secrets};
use huxflux_kernel::Result;
use huxflux_policy::waiting_requests;
use huxflux_store::Tx;
use huxflux_tasks::{Filter, has_finished_work, tasks};
use rusqlite::Connection;

use crate::{
    projects_events::ProjectEvent,
    projects_flow::publish,
    projects_model::{ProjectRecord, ProjectState},
    projects_store,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reached {
    pub(crate) at_ms: i64,
    /// The user has reacted to it, so it isn't shown again before there was new work.
    pub(crate) is_seen: bool,
}

/// How things are, once all events were handled.
#[derive(Clone, Copy, Debug)]
struct Now {
    has_work: bool,
    /// Something was done, nobody works, and the leader has reported.
    is_over: bool,
}

fn next(before: Option<Reached>, now: Now, at_ms: i64) -> Option<Reached> {
    match before {
        _ if now.has_work => None,
        None if now.is_over => Some(Reached { at_ms, is_seen: false }),
        same => same,
    }
}

/// Comes after the leaders were told, because one that hears something isn't done.
pub(crate) fn notice_reached(tx: &mut Tx<'_>) -> Result<()> {
    for project in projects_store::projects(tx.connection())? {
        if project.state != ProjectState::Active {
            continue;
        }
        let now = look(tx.connection(), &project)?;
        save(tx, &project, next(project.reached, now, tx.now().as_millisecond()))?;
    }
    Ok(())
}

pub(crate) fn seen(tx: &mut Tx<'_>, project: &ProjectRecord) -> Result<()> {
    save(tx, project, project.seen())
}

fn save(tx: &mut Tx<'_>, project: &ProjectRecord, reached: Option<Reached>) -> Result<()> {
    if project.reached == reached {
        return Ok(());
    }
    let project = ProjectRecord { reached, ..project.clone() };
    projects_store::save_project(tx.connection(), &project)?;
    publish(tx, None, &project, ProjectEvent::Changed)
}

fn look(connection: &Connection, project: &ProjectRecord) -> Result<Now> {
    let id = project.id;
    let has_work = !tasks(connection, &Filter { project: Some(id), ..Filter::default() })?.is_empty()
        || !projects_store::open_merges(connection, id)?.is_empty();
    let is_over = !has_work
        && has_finished_work(connection, id)?
        && busy_workers(connection, id)?.is_empty()
        && !projects_store::unsent_news(connection, id)?.iter().any(|news| news.urgency.wakes())
        && !waiting_requests(connection)?.iter().any(|request| request.project == Some(id))
        && !waiting_secrets(connection)?.iter().any(|request| request.project == Some(id))
        && has_reported(connection, project)?;
    Ok(Now { has_work, is_over })
}

fn has_reported(connection: &Connection, project: &ProjectRecord) -> Result<bool> {
    let leader = agent(connection, project.leader)?;
    let last = turn_result(connection, project.leader)?;
    let is_finished = last.is_some_and(|turn| turn.state == TurnState::Finished);
    Ok(is_finished && leader.activity == Activity::Idle && leader.waiting_messages == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_shown_once_until_there_was_new_work() {
        let (over, busy) = (Now { has_work: false, is_over: true }, Now { has_work: true, is_over: false });
        let talking = Now { has_work: false, is_over: false };
        let at = |at_ms, is_seen| Some(Reached { at_ms, is_seen });
        for (before, now, expected) in [
            (None, talking, None),
            (None, busy, None),
            (None, over, at(9, false)),
            (at(5, false), over, at(5, false)),
            (at(5, false), talking, at(5, false)),
            (at(5, true), over, at(5, true)),
            (at(5, false), busy, None),
            (at(5, true), busy, None),
        ] {
            assert_eq!(next(before, now, 9), expected, "{before:?} {now:?}");
        }
    }
}

//! What to do next for one connection. Reads only.

use huxflux_kernel::{Result, TaskId};
use huxflux_tasks::{Comment, Progress, TaskNow, comments_after, task_now};
use rusqlite::Connection;

use crate::{
    trackers_model::Sends,
    trackers_saved::{Link, Saved, Search, Settings},
    trackers_schedule::{changed_within, next_read},
    trackers_store,
    trackers_sync::{Act, Sides, act},
    trackers_tracker::Target,
};

/// How many issues are read together.
const TOGETHER: usize = 50;

#[derive(Clone, Debug)]
pub(crate) enum Plan {
    Ask(Box<What>),
    /// Nothing has to be asked for this.
    Settle(TaskId),
    /// Until this time, or until something happens.
    Wait(Option<i64>),
}

/// One thing to ask an issue tracker.
#[derive(Clone, Debug)]
pub(crate) enum What {
    Person,
    /// One that was never read comes alone, because it can have another key by now.
    Issues(Vec<Link>),
    Comments(Link),
    Move(Link, Target),
    Comment(Link, Comment),
    Matching(Search),
}

impl What {
    pub(crate) fn link(&self) -> Option<&Link> {
        match self {
            Self::Comments(link) | Self::Move(link, _) | Self::Comment(link, _) => Some(link),
            Self::Issues(links) => links.first().filter(|link| link.issue.is_none()),
            Self::Person | Self::Matching(_) => None,
        }
    }

    /// Nobody waits for it, so it keeps to the hub's share of the limit.
    pub(crate) fn is_background(&self) -> bool {
        match self {
            Self::Issues(links) => links.iter().all(|link| link.state.read_at_ms.is_some()),
            Self::Matching(_) => true,
            Self::Comments(link) => link.state.sending.is_none(),
            Self::Person | Self::Move(..) | Self::Comment(..) => false,
        }
    }
}

pub(crate) fn sides(link: &Link, now: &TaskNow, settings: &Settings) -> Sides {
    Sides {
        task: now.progress,
        issue: settings.progress(&link.state.now),
        seen_task: link.state.seen_task,
        seen_issue: link.state.seen_issue,
        has_worker: now.progress == Progress::Started,
        sends: settings.sends.state,
    }
}

fn has_to_settle(link: &Link, now: &TaskNow, settings: &Settings) -> bool {
    let is_done = now.progress == Progress::Done;
    let sides = sides(link, now, settings);
    let has_moved = (sides.task, sides.issue) != (sides.seen_task, sides.seen_issue);
    (has_moved && act(sides) != Act::MoveIssue) || link.state.told_result != is_done
}

pub(crate) fn plan(connection: &Connection, saved: &Saved, now_ms: i64) -> Result<Plan> {
    let state = &saved.state;
    if state.wait_until_ms > now_ms {
        return Ok(Plan::Wait(Some(state.wait_until_ms)));
    }
    if state.person.is_none() {
        return Ok(Plan::Ask(Box::new(What::Person)));
    }
    let free_at_ms = state.limit.map_or(now_ms, |limit| limit.free_at_ms(now_ms));
    let mut wake: Option<i64> = None;
    let mut wait = |until: i64| wake = Some(wake.map_or(until, |wake| wake.min(until)));

    let mut due = Vec::new();
    for link in trackers_store::links(connection, saved.id)? {
        let task = task_now(connection, link.task)?;
        if link.issue.is_some() && link.state.read_at_ms.is_some() {
            if has_to_settle(&link, &task, &saved.settings) {
                return Ok(Plan::Settle(link.task));
            }
            if link.state.wait_until_ms > now_ms {
                wait(link.state.wait_until_ms);
            } else if let Some(what) = to_exchange(connection, saved, &link, &task)? {
                if !what.is_background() || free_at_ms <= now_ms {
                    return Ok(Plan::Ask(Box::new(what)));
                }
                wait(free_at_ms);
            }
        }
        let next = match link.state.read_at_ms {
            Some(read) => {
                next_read(read, link.state.changed_at_ms, task.progress).map(|at| at.max(free_at_ms))
            }
            None => Some(link.state.wait_until_ms),
        };
        due.extend(next.map(|at| (at, link)));
    }
    if let Some(links) = to_read(&due, now_ms) {
        return Ok(Plan::Ask(Box::new(What::Issues(links))));
    }
    for (at, _) in &due {
        wait(*at);
    }
    if !saved.settings.filters.is_empty() {
        let at = if state.search.is_some() { now_ms } else { state.filters_next_at_ms };
        let at = at.max(free_at_ms);
        if at <= now_ms {
            let new = || Search {
                began_at_ms: now_ms,
                changed_within_ms: changed_within(state.filters_read_at_ms, now_ms),
                page: None,
            };
            let search = state.search.clone().unwrap_or_else(new);
            return Ok(Plan::Ask(Box::new(What::Matching(search))));
        }
        wait(at);
    }
    Ok(Plan::Wait(wake))
}

/// `due` says when to read each. New ones come first.
fn to_read(due: &[(i64, Link)], now_ms: i64) -> Option<Vec<Link>> {
    let is_due = |at: i64| at <= now_ms;
    let first_new = due.iter().find(|(at, link)| is_due(*at) && link.issue.is_none());
    if let Some((_, new)) = first_new {
        return Some(vec![new.clone()]);
    }
    let mut known: Vec<_> = due.iter().filter(|(_, link)| link.issue.is_some()).collect();
    known.sort_by_key(|(at, _)| *at);
    known.first().filter(|(at, _)| is_due(*at))?;
    // Others come along, so that they are due together from then on.
    Some(known.into_iter().take(TOGETHER).map(|(_, link)| link.clone()).collect())
}

fn to_exchange(connection: &Connection, saved: &Saved, link: &Link, task: &TaskNow) -> Result<Option<What>> {
    // First whether the last one arrived. Sending it again would repeat it.
    if link.state.sending.is_some() || link.state.wants_comments {
        return Ok(Some(What::Comments(link.clone())));
    }
    if task.issue.is_gone {
        return Ok(None);
    }
    let sends = saved.settings.sends;
    if act(sides(link, task, &saved.settings)) == Act::MoveIssue {
        let name = saved.settings.states.get(&task.progress).cloned();
        return Ok(Some(What::Move(link.clone(), Target { progress: task.progress, name })));
    }
    let comments = comments_after(connection, link.task, link.state.handled)?;
    let next = comments.into_iter().find(|comment| is_sent(sends, &comment.author));
    Ok(next.map(|comment| What::Comment(link.clone(), comment)))
}

fn is_sent(sends: Sends, author: &str) -> bool {
    match author {
        "user" => sends.comments,
        "hub" => sends.result,
        agent => sends.agent_comments && is_agent(agent),
    }
}

/// Never what someone wrote in the tracker.
pub(crate) fn is_agent(author: &str) -> bool {
    author.parse::<huxflux_kernel::AgentId>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_user_wants_is_sent_and_never_what_came_from_there() {
        let agent = huxflux_kernel::AgentId::generate().to_string();
        let all = Sends { state: true, result: true, comments: true, agent_comments: true };
        let none = Sends { state: true, result: false, comments: false, agent_comments: false };
        let sent = |sends| ["user", "hub", &agent, "issue:user", "issue:hub"].map(|by| is_sent(sends, by));
        assert_eq!(sent(all), [true, true, true, false, false]);
        assert_eq!(sent(Sends::default()), [true, true, false, false, false]);
        assert_eq!(sent(none), [false; 5]);
    }
}

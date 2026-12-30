use huxflux_kernel::{Error, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tasks::{IssueNews, NewTask, TaskIssue, comments_after, create_task, follow_issue, task_now};
use rusqlite::Connection;
use url::Url;

use crate::{
    trackers_answers::publish,
    trackers_model::{NewIssue, tracker_not_found},
    trackers_saved::{Link, LinkState, Saved},
    trackers_store,
    trackers_tracker::{Trackers, find_key},
};

/// Links an issue to a task, and creates one if none is given. The issue is read right afterwards.
pub fn add_issue(tx: &mut Tx<'_>, caller: Caller, trackers: &Trackers, new: &NewIssue) -> Result<TaskId> {
    caller.require_user()?;
    let (saved, key) = find_issue(tx.connection(), trackers, new)?;
    let links = trackers_store::links(tx.connection(), saved.id)?;
    if let Some(link) = links.iter().find(|link| link.key == key) {
        return match new.task {
            Some(task) if task != link.task => {
                Err(Error::conflict("issue_has_task", "Another task is already linked to this issue."))
            }
            _ => Ok(link.task),
        };
    }
    let task = match new.task {
        Some(task) => task,
        None => create_task(
            tx,
            caller,
            NewTask {
                title: key.clone(),
                project: new.project,
                repository: new.repository,
                choose_repository: new.repository.is_none(),
                ..NewTask::default()
            },
        )?,
    };
    if trackers_store::link(tx.connection(), task)?.is_some() {
        return Err(Error::conflict("task_has_issue", "This task is already linked to another issue."));
    }
    let before = task_now(tx.connection(), task)?.issue;
    // Text that came from a tracker stays marked as such.
    let wrote_text = new.task.is_none() || before.wrote_text;
    let issue = TaskIssue { key: key.clone(), is_linked: true, wrote_text, ..TaskIssue::default() };
    follow_issue(tx, task, IssueNews { issue, ..IssueNews::default() })?;
    let handled = comments_after(tx.connection(), task, None)?.last().map(|last| last.id);
    let state = LinkState::new(handled, tx.now().as_millisecond());
    let link = Link { task, connection: saved.id, key, issue: None, state };
    trackers_store::save_link(tx.connection(), &link)?;
    publish(tx, Some(caller), saved)?;
    Ok(task)
}

fn find_issue(connection: &Connection, trackers: &Trackers, new: &NewIssue) -> Result<(Saved, String)> {
    let mut connections = trackers_store::connections(connection)?;
    if let Some(id) = new.tracker {
        connections.retain(|saved| saved.id == id);
        if connections.is_empty() {
            return Err(tracker_not_found());
        }
    }
    if let Ok(address) = new.issue.trim().parse::<Url>() {
        for saved in connections {
            if let Some(key) = trackers.find(&saved.tracker)?.recognise(&saved.access, &address) {
                return Ok((saved, key));
            }
        }
        return Err(Error::invalid("unknown_issue", "None of your issue trackers has this address."));
    }
    let key = find_key(&new.issue)
        .ok_or_else(|| Error::invalid("unknown_issue", "Give the address of an issue, or its key."))?;
    let mut connections = connections.into_iter();
    match (connections.next(), connections.next()) {
        (Some(saved), None) => Ok((saved, key)),
        (None, _) => Err(tracker_not_found()),
        _ => Err(Error::invalid("which_tracker", "Say in which issue tracker it is.")),
    }
}

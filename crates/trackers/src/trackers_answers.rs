//! Saves what an issue tracker answered, or why it didn't.

use huxflux_kernel::{CommentId, Limit, Result, wait_after};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tasks::{IssueNews, TaskIssue, follow_issue, task_now, task_with_issue};

use crate::{
    trackers_model::Trouble,
    trackers_plan::What,
    trackers_saved::{Link, LinkState, Saved, Search},
    trackers_schedule::{FILTERS_MS, HOUR_MS, MINUTE_MS, SECOND_MS},
    trackers_settling::{adopt, gone, once, read, read_comments},
    trackers_store,
    trackers_tracker::{
        Answer, IssueComment, IssueState, Issues, Page, Person, TrackerError, TrackerErrorKind,
    },
};

/// More unfinished work than this isn't brought in by filters.
const MOST_LINKS: usize = 500;

pub(crate) enum Found {
    Person(Person),
    Issues(Issues),
    Comments(Vec<IssueComment>),
    Moved(IssueState),
    Commented(String),
    Matching(Page),
}

pub(crate) fn publish(tx: &mut Tx<'_>, by: Option<Caller>, saved: Saved) -> Result<()> {
    tx.publish(NewEvent {
        topic: format!("tracker:{}", saved.id),
        kind: "tracker.changed",
        actor: by.map(Caller::name),
        data: serde_json::to_value(saved.shown())?,
    })
}

/// Before it is sent, because the answer may never come.
pub(crate) fn begin_comment(tx: &mut Tx<'_>, link: &Link, comment: CommentId) -> Result<bool> {
    let Some(mut link) = still_linked(tx, link)? else { return Ok(false) };
    link.state.sending = Some(comment);
    trackers_store::save_link(tx.connection(), &link)?;
    Ok(true)
}

pub(crate) fn save(tx: &mut Tx<'_>, asked: &Saved, what: &What, answer: Answer<Found>) -> Result<()> {
    // It may have been changed or removed while the request was on its way.
    let Some(before) = trackers_store::connection(tx.connection(), asked.id)? else { return Ok(()) };
    let mut saved = before.clone();
    let is_same_key = before.access.key == asked.access.key;
    let now_ms = tx.now().as_millisecond();
    if let Some(used) = answer.used.filter(|_| is_same_key) {
        saved.state.limit = Some(Limit::after(saved.state.limit, used, what.is_background(), now_ms));
    }
    let error = answer.result.as_ref().err().cloned();
    if is_same_key {
        note(&mut saved, what, error.as_ref(), now_ms);
    }
    match answer.result {
        Ok(Found::Person(person)) if is_same_key => saved.belongs_to(person),
        Ok(Found::Matching(page)) => found_matching(tx, asked, &mut saved, what, page)?,
        Ok(Found::Issues(issues)) => found_issues(tx, &saved, what, issues)?,
        Ok(found) => found_for_link(tx, &saved, what, found)?,
        Err(error) => failed(tx, asked, &mut saved, what, &error)?,
    }
    trackers_store::save_connection(tx.connection(), &saved)?;
    if saved.clone().shown() == before.shown() { Ok(()) } else { publish(tx, None, saved) }
}

/// How long to leave the whole connection alone.
fn note(saved: &mut Saved, what: &What, error: Option<&TrackerError>, now_ms: i64) {
    let state = &mut saved.state;
    let failures = state.failures + 1;
    let after = |first, longest| Some(now_ms + wait_after(failures, first, longest));
    let concerns_all = match what {
        What::Person => true,
        What::Issues(_) => what.link().is_none(),
        _ => false,
    };
    let until = error.and_then(|error| match error.kind {
        TrackerErrorKind::RateLimited { until_ms } => {
            until_ms.filter(|until| *until > now_ms).or(after(MINUTE_MS, HOUR_MS))
        }
        TrackerErrorKind::NotSignedIn => after(MINUTE_MS, HOUR_MS / 2),
        TrackerErrorKind::Unavailable => after(5 * SECOND_MS, 10 * MINUTE_MS),
        _ if concerns_all => after(MINUTE_MS, HOUR_MS),
        _ => None,
    });
    state.failures = until.map_or(0, |_| failures);
    state.problem = until.and(error).map(Trouble::from);
    state.wait_until_ms = until.unwrap_or(0);
}

fn still_linked(tx: &Tx<'_>, asked: &Link) -> Result<Option<Link>> {
    let link = trackers_store::link(tx.connection(), asked.task)?;
    let is_same = |link: &Link| (link.connection, &link.issue) == (asked.connection, &asked.issue);
    Ok(link.filter(is_same))
}

fn found_for_link(tx: &mut Tx<'_>, saved: &Saved, what: &What, found: Found) -> Result<()> {
    let Some(asked) = what.link() else { return Ok(()) };
    let Some(mut link) = still_linked(tx, asked)? else { return Ok(()) };
    match (what, found) {
        (What::Comments(_), Found::Comments(comments)) => return read_comments(tx, link, comments),
        (What::Move(_, to), Found::Moved(state)) => {
            let now_ms = tx.now().as_millisecond();
            link.state.seen_task = to.progress;
            link.state.seen_issue = saved.settings.progress(&state);
            link.state.moved_from = Some((link.state.now, now_ms));
            link.state.now = state.clone();
            link.state.changed_at_ms = now_ms;
            let progress = Some(link.state.seen_issue);
            let issue = task_now(tx.connection(), link.task)?.issue;
            follow(tx, &link, TaskIssue { state: Some(state.name), progress, ..issue })?;
        }
        (What::Comment(_, comment), Found::Commented(id)) => {
            trackers_store::add_comment(tx.connection(), link.task, &id)?;
            link.state.handled = Some(comment.id);
            link.state.sending = None;
        }
        _ => return Ok(()),
    }
    if link.state.failures > 0 {
        link.state.failures = 0;
        let issue = task_now(tx.connection(), link.task)?.issue;
        follow(tx, &link, TaskIssue { problem: None, ..issue })?;
    }
    trackers_store::save_link(tx.connection(), &link)
}

fn follow(tx: &mut Tx<'_>, link: &Link, issue: TaskIssue) -> Result<()> {
    follow_issue(tx, link.task, IssueNews { issue, ..IssueNews::default() })
}

fn found_issues(tx: &mut Tx<'_>, saved: &Saved, what: &What, issues: Issues) -> Result<()> {
    let What::Issues(links) = what else { return Ok(()) };
    let Issues { mut found, failed } = issues;
    for asked in links {
        let Some(link) = still_linked(tx, asked)? else { continue };
        let index = match &link.issue {
            Some(id) => found.iter().position(|issue| issue.id == *id),
            // It was asked for alone, and may have another key by now.
            None => (!found.is_empty()).then_some(0),
        };
        match (index, &link.issue) {
            (Some(index), _) => read(tx, saved, link, found.swap_remove(index))?,
            (None, Some(id)) if failed.contains(id) => {
                let read_at_ms = Some(tx.now().as_millisecond());
                let state = LinkState { read_at_ms, ..link.state.clone() };
                trackers_store::save_link(tx.connection(), &Link { state, ..link })?;
            }
            (None, Some(_)) => gone(tx, link)?,
            (None, None) => {
                let message = "The issue tracker doesn't have this issue, or the account can't see it.";
                let error = TrackerError { kind: TrackerErrorKind::NotFound, message: message.into() };
                link_failed(tx, link, &error)?;
            }
        }
    }
    Ok(())
}

fn found_matching(tx: &mut Tx<'_>, asked: &Saved, saved: &mut Saved, what: &What, page: Page) -> Result<()> {
    let What::Matching(search) = what else { return Ok(()) };
    if saved.settings.filters != asked.settings.filters {
        return Ok(());
    }
    saved.state.filter_problem = None;
    let mut count = trackers_store::links(tx.connection(), saved.id)?.len();
    for issue in page.issues {
        let fits = saved.settings.filters.iter().find(|filter| filter.fits(&issue)).cloned();
        let Some(filter) = fits.filter(|_| !saved.settings.progress(&issue.state).is_over()) else {
            continue;
        };
        if trackers_store::is_linked(tx.connection(), saved.id, &issue.id)?
            || task_with_issue(tx.connection(), &issue.url)?.is_some()
        {
            continue;
        }
        if count >= MOST_LINKS {
            let message = format!("More than {MOST_LINKS} issues are linked, so no more are brought in.");
            saved.state.filter_problem = Some(Trouble { code: "too_many_issues".into(), message });
            break;
        }
        count += 1;
        adopt(tx, saved, &filter, issue)?;
    }
    // One that gives the same page again would never end.
    let next = page.next.filter(|next| search.page.as_ref() != Some(next));
    saved.state.search = next.map(|next| Search { page: Some(next), ..search.clone() });
    if saved.state.search.is_none() {
        saved.state.filters_read_at_ms = Some(search.began_at_ms);
        saved.state.filters_next_at_ms = tx.now().as_millisecond() + FILTERS_MS;
    }
    Ok(())
}

fn failed(
    tx: &mut Tx<'_>,
    asked: &Saved,
    saved: &mut Saved,
    what: &What,
    error: &TrackerError,
) -> Result<()> {
    if let What::Matching(_) = what
        && is_about_the_request(error.kind)
        && saved.settings.filters == asked.settings.filters
    {
        saved.state.filter_problem = Some(error.into());
        saved.state.search = None;
        saved.state.filters_next_at_ms = tx.now().as_millisecond() + HOUR_MS;
    }
    let Some(link) = what.link() else { return Ok(()) };
    let Some(mut link) = still_linked(tx, link)? else { return Ok(()) };
    if let What::Comment(_, comment) = what
        && error.kind != TrackerErrorKind::Unavailable
    {
        link.state.sending = None;
        if error.kind == TrackerErrorKind::Refused {
            // The next ones shouldn't wait for one that is never accepted.
            link.state.handled = Some(comment.id);
            trackers_store::add_comment(tx.connection(), link.task, &once(comment.id))?;
        }
    }
    link_failed(tx, link, error)
}

const fn is_about_the_request(kind: TrackerErrorKind) -> bool {
    matches!(kind, TrackerErrorKind::NotFound | TrackerErrorKind::NotAllowed | TrackerErrorKind::Refused)
}

/// Only this link waits. The others go on.
fn link_failed(tx: &mut Tx<'_>, mut link: Link, error: &TrackerError) -> Result<()> {
    let is_about_it = is_about_the_request(error.kind);
    if is_about_it || error.kind == TrackerErrorKind::Unavailable {
        link.state.failures += 1;
        let (first, longest) =
            if is_about_it { (5 * MINUTE_MS, 6 * HOUR_MS) } else { (15 * SECOND_MS, HOUR_MS / 2) };
        let now_ms = tx.now().as_millisecond();
        link.state.wait_until_ms = now_ms + wait_after(link.state.failures, first, longest);
        let issue = task_now(tx.connection(), link.task)?.issue;
        follow(tx, &link, TaskIssue { problem: Some(error.message.clone()), ..issue })?;
    }
    trackers_store::save_link(tx.connection(), &link)
}

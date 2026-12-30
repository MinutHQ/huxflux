//! What an issue tracker's answer changes in tasks.

use huxflux_kernel::{Result, TaskId};
use huxflux_policy::Caller;
use huxflux_pulls::pulls_of;
use huxflux_store::Tx;
use huxflux_tasks::{
    Comment, IssueNews, NewTask, Progress, TaskIssue, TaskNow, comment_as, comments_after, create_task,
    follow_issue, task_now,
};

use crate::{
    trackers_model::Filter,
    trackers_plan::{is_agent, sides},
    trackers_saved::{Link, LinkState, Saved},
    trackers_schedule::MINUTE_MS,
    trackers_store,
    trackers_sync::{Act, act},
    trackers_tracker::{Issue, IssueComment},
};

/// As long as this, a tracker may still give the state that the hub has just changed.
const OLD_ANSWERS_MS: i64 = 2 * MINUTE_MS;
const MOST_TITLE: usize = 100;
const MOST_TEXT: usize = 50_000;

/// Lets the side that didn't move follow, if that needs no request.
pub(crate) fn settle(tx: &mut Tx<'_>, saved: &Saved, mut link: Link) -> Result<()> {
    let task = task_now(tx.connection(), link.task)?;
    let sides = sides(&link, &task, &saved.settings);
    let mut progress = task.progress;
    match act(sides) {
        Act::MoveIssue => {}
        Act::Settle => (link.state.seen_task, link.state.seen_issue) = (sides.task, sides.issue),
        Act::MoveTask => {
            let news = IssueNews { issue: task.issue, content: None, moved_to: Some(sides.issue) };
            follow_issue(tx, link.task, news)?;
            progress = task_now(tx.connection(), link.task)?.progress;
            (link.state.seen_task, link.state.seen_issue) = (progress, sides.issue);
        }
    }
    let is_done = progress == Progress::Done;
    if is_done && !link.state.told_result && saved.settings.sends.result {
        let text = match task.worker {
            Some(worker) => result(tx, worker)?,
            None => None,
        };
        if let Some(text) = text {
            comment_as(tx, link.task, "hub".into(), &text)?;
        }
    }
    link.state.told_result = is_done;
    trackers_store::save_link(tx.connection(), &link)
}

fn result(tx: &Tx<'_>, worker: huxflux_kernel::AgentId) -> Result<Option<String>> {
    let pulls = pulls_of(tx.connection(), worker)?;
    let urls: Vec<_> = pulls.into_iter().filter_map(|pull| Some(pull.summary?.url)).collect();
    Ok((!urls.is_empty()).then(|| format!("Done: {}", urls.join(" "))))
}

/// An issue that was just read.
pub(crate) fn read(tx: &mut Tx<'_>, saved: &Saved, mut link: Link, issue: Issue) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    let task = task_now(tx.connection(), link.task)?;
    let is_first = link.issue.is_none();
    if is_first && trackers_store::is_linked(tx.connection(), saved.id, &issue.id)? {
        let problem = Some(format!("Another task is already linked to {}.", issue.key));
        trackers_store::remove_link(tx.connection(), link.task)?;
        let issue = TaskIssue { is_linked: false, problem, ..task.issue };
        return follow_issue(tx, link.task, IssueNews { issue, ..IssueNews::default() });
    }
    link.state.read_at_ms = Some(now_ms);
    let is_old = |(from, at): &(_, i64)| *from == issue.state && now_ms - at < OLD_ANSWERS_MS;
    if link.state.moved_from.as_ref().is_some_and(is_old) {
        return trackers_store::save_link(tx.connection(), &link);
    }
    link.state.moved_from = None;
    if link.state.version != issue.version {
        link.state.changed_at_ms = now_ms;
        link.state.wants_comments = true;
    }
    if is_first {
        (link.state.failures, link.state.wait_until_ms) = (0, 0);
        link.state.seen_issue = saved.settings.progress(&issue.state);
        link.state.told_result = task.progress == Progress::Done;
    }
    let news = news(saved, &link, &task, &issue);
    link.issue = Some(issue.id);
    link.key = issue.key;
    link.state.version = issue.version;
    link.state.now = issue.state;
    follow_issue(tx, link.task, news)?;
    settle(tx, saved, link)
}

fn news(saved: &Saved, link: &Link, task: &TaskNow, issue: &Issue) -> IssueNews {
    let before = task.issue.clone();
    let progress = saved.settings.progress(&issue.state);
    let content = before.wrote_text.then(|| (title(issue), cut(&issue.text, MOST_TEXT)));
    let issue = TaskIssue {
        key: issue.key.clone(),
        url: Some(issue.url.clone()),
        state: Some(issue.state.name.clone()),
        progress: Some(progress),
        priority: issue.priority.clone(),
        labels: issue.labels.clone(),
        is_linked: true,
        wrote_text: before.wrote_text,
        is_gone: false,
        goes_on: before.goes_on && progress.is_over(),
        // Something couldn't be sent, and reading doesn't change that.
        problem: before.problem.filter(|_| link.state.failures > 0),
    };
    IssueNews { issue, content, moved_to: None }
}

/// An issue that was deleted, or that the account can't see any more.
pub(crate) fn gone(tx: &mut Tx<'_>, mut link: Link) -> Result<()> {
    let task = task_now(tx.connection(), link.task)?;
    link.state.read_at_ms = Some(tx.now().as_millisecond());
    // If it comes back, everything about it is news.
    link.state.version = String::new();
    trackers_store::save_link(tx.connection(), &link)?;
    let issue = TaskIssue { is_gone: true, ..task.issue };
    follow_issue(tx, link.task, IssueNews { issue, ..IssueNews::default() })
}

/// Creates a task for an issue that matches a filter.
pub(crate) fn adopt(tx: &mut Tx<'_>, saved: &Saved, filter: &Filter, issue: Issue) -> Result<TaskId> {
    let new = NewTask {
        title: title(&issue),
        text: cut(&issue.text, MOST_TEXT),
        project: filter.into,
        repository: filter.repository,
        choose_repository: filter.repository.is_none(),
        ..NewTask::default()
    };
    let task = create_task(tx, Caller::User, new)?;
    let written = TaskIssue { is_linked: true, wrote_text: true, ..TaskIssue::default() };
    follow_issue(tx, task, IssueNews { issue: written, ..IssueNews::default() })?;
    let state = LinkState::new(None, tx.now().as_millisecond());
    let link = Link { task, connection: saved.id, key: issue.key.clone(), issue: None, state };
    trackers_store::save_link(tx.connection(), &link)?;
    read(tx, saved, link, issue)?;
    Ok(task)
}

/// Copies what is new, and finds out whether the hub's last comment arrived.
pub(crate) fn read_comments(tx: &mut Tx<'_>, mut link: Link, mut comments: Vec<IssueComment>) -> Result<()> {
    let mut news = Vec::new();
    comments.sort_by(|one, other| (one.at_ms, &one.id).cmp(&(other.at_ms, &other.id)));
    for comment in comments {
        if !trackers_store::has_comment(tx.connection(), link.task, &comment.id)? {
            news.push(comment);
        }
    }
    if let Some(id) = link.state.sending.take() {
        let all = comments_after(tx.connection(), link.task, None)?;
        let sent = all.into_iter().find(|comment| comment.id == id).map(|sent| outgoing(&sent));
        let arrived = news.iter().position(|one| {
            one.id == once(id) || one.is_own && sent.as_ref().is_some_and(|sent| is_same(sent, &one.text))
        });
        if let Some(index) = arrived {
            let arrived = news.remove(index);
            trackers_store::add_comment(tx.connection(), link.task, &arrived.id)?;
            link.state.handled = Some(id);
        }
    }
    for comment in news {
        trackers_store::add_comment(tx.connection(), link.task, &comment.id)?;
        if !comment.text.trim().is_empty() {
            let author = format!("issue:{}", cut(&comment.author, MOST_TITLE));
            comment_as(tx, link.task, author, &cut(&comment.text, MOST_TEXT))?;
        }
    }
    link.state.wants_comments = false;
    trackers_store::save_link(tx.connection(), &link)
}

pub(crate) fn outgoing(comment: &Comment) -> String {
    if is_agent(&comment.author) {
        return format!("An agent wrote:\n\n{}", comment.text);
    }
    comment.text.clone()
}

/// The same for every try, in the form that trackers expect of random IDs.
pub(crate) fn once(id: huxflux_kernel::CommentId) -> String {
    let id = id.to_string();
    let digits = id.rsplit('_').next().unwrap_or_default();
    let parts = [(0, 8), (8, 12), (13, 16), (16, 20), (20, 32)];
    let parts = parts.map(|(from, to)| digits.get(from..to).unwrap_or_default());
    let [first, second, third, fourth, fifth] = parts;
    format!("{first}-{second}-4{third}-{fourth}-{fifth}")
}

/// Trackers change spaces and marks, but not the words.
fn is_same(one: &str, other: &str) -> bool {
    let words = |text: &str| text.chars().filter(|letter| letter.is_alphanumeric()).collect::<String>();
    words(one) == words(other)
}

fn title(issue: &Issue) -> String {
    let title: String = issue.title.trim().chars().take(MOST_TITLE).collect();
    if title.is_empty() { issue.key.clone() } else { title }
}

fn cut(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let end = (0..=most).rev().find(|end| text.is_char_boundary(*end)).unwrap_or_default();
    format!("{}…", text.get(..end).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_has_the_same_random_id_for_every_try() {
        let id: huxflux_kernel::CommentId = "cmt_0199a1b2c3d47e5f8a6b7c8d9e0f1a2b".parse().unwrap();
        assert_eq!(once(id), "0199a1b2-c3d4-4e5f-8a6b-7c8d9e0f1a2b");
    }

    #[test]
    fn a_comment_is_recognised_by_its_words() {
        assert!(is_same("Fix *this* now\n\n- a", "Fix this now • a"));
        assert!(!is_same("Fix this now", "Fix that now"));
    }

    #[test]
    fn long_texts_are_cut_between_letters() {
        assert_eq!((cut("ab", 2), cut("aéé", 2), cut("aéé", 3)), ("ab".into(), "a…".into(), "aé…".into()));
    }
}

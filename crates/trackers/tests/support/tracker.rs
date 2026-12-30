//! An issue tracker in memory. It counts requests, and can fail or repeat old answers.

use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
};

use huxflux_kernel::Used;
use huxflux_tasks::Progress;
use huxflux_trackers::{
    Access, Answer, Filter, Issue, IssueComment, IssueState, Issues, Page, Person, Target, Tracker,
    TrackerError, TrackerErrorKind, TrackerInfo, pick,
};
use tokio::sync::Notify;
use url::Url;

pub(crate) const PAGE: usize = 2;

#[derive(Clone)]
pub(crate) enum Fault {
    Error(TrackerErrorKind),
    /// It does what was asked, but the answer never arrives.
    Lost,
    /// What was true before the last change.
    Old,
    /// This issue couldn't be read this time.
    Failed(String),
}

#[derive(Default)]
struct Known {
    issues: Vec<Issue>,
    before: Vec<Issue>,
    comments: Vec<(String, IssueComment)>,
    asked: Vec<String>,
    faults: VecDeque<Fault>,
    used: Option<Used>,
    changes: u32,
}

#[derive(Default)]
pub(crate) struct Own {
    known: Mutex<Known>,
    /// The next request waits until the test lets it go.
    pub(crate) held: std::sync::atomic::AtomicBool,
    pub(crate) arrived: Notify,
    pub(crate) released: Notify,
}

pub(crate) fn state(progress: Progress) -> IssueState {
    let name = match progress {
        Progress::Open => "Todo",
        Progress::Started => "Doing",
        Progress::Done => "Done",
        Progress::Closed => "Canceled",
    };
    IssueState { name: name.into(), progress }
}

impl Known {
    fn change(&mut self, issue: &str, change: impl FnOnce(&mut Issue)) {
        self.before = self.issues.clone();
        self.changes += 1;
        let version = self.changes.to_string();
        let issue = self.issues.iter_mut().find(|known| known.id == issue || known.key == issue).unwrap();
        change(issue);
        issue.version = version;
    }

    fn comment(&mut self, issue: &str, id: &str, author: &str, text: &str) {
        let at_ms = i64::from(self.changes);
        let is_own = author == "me";
        let comment = IssueComment { id: id.into(), author: author.into(), is_own, text: text.into(), at_ms };
        self.comments.push((issue.into(), comment));
        self.change(issue, |_| {});
    }
}

impl Own {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap()
    }

    /// Its ID is `id-` and the number.
    pub(crate) fn add(&self, number: u32) {
        let issue = Issue {
            id: format!("id-{number}"),
            key: format!("WEB-{number}"),
            url: format!("https://issues.example.com/WEB-{number}"),
            title: format!("Issue {number}"),
            text: "It fails.".into(),
            state: state(Progress::Open),
            priority: Some("High".into()),
            labels: vec!["agent".into()],
            projects: vec!["WEB".into()],
            is_mine: false,
            version: "0".into(),
        };
        self.known().issues.push(issue);
    }

    pub(crate) fn change(&self, issue: &str, change: impl FnOnce(&mut Issue)) {
        self.known().change(issue, change);
    }

    pub(crate) fn move_to(&self, issue: &str, progress: Progress) {
        self.change(issue, |issue| issue.state = state(progress));
    }

    pub(crate) fn remove(&self, issue: &str) -> Issue {
        let mut known = self.known();
        let index = known.issues.iter().position(|known| known.id == issue).unwrap();
        known.issues.remove(index)
    }

    pub(crate) fn put(&self, issue: Issue) {
        self.known().issues.push(issue);
    }

    pub(crate) fn progress(&self, issue: &str) -> Progress {
        self.known().issues.iter().find(|known| known.id == issue).unwrap().state.progress
    }

    pub(crate) fn say(&self, issue: &str, author: &str, text: &str) {
        let id = format!("comment-{}", self.known().comments.len());
        self.known().comment(issue, &id, author, text);
    }

    pub(crate) fn said(&self) -> Vec<String> {
        self.known().comments.iter().map(|(_, one)| format!("{}: {}", one.author, one.text)).collect()
    }

    pub(crate) fn fail(&self, faults: &[Fault]) {
        self.known().faults.extend(faults.iter().cloned());
    }

    pub(crate) fn limit(&self, used: Used) {
        self.known().used = Some(used);
    }

    /// The requests since the last call, such as `issues id-1 id-2`.
    pub(crate) fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.known().asked)
    }

    async fn answer<T>(
        &self,
        asked: String,
        work: impl FnOnce(&mut Known) -> Result<T, TrackerError>,
    ) -> Answer<T> {
        let answer = {
            let mut known = self.known();
            known.asked.push(asked);
            let result = match known.faults.pop_front() {
                Some(Fault::Error(kind)) => Err(TrackerError { kind, message: "No.".into() }),
                Some(Fault::Lost) => {
                    work(&mut known).ok();
                    Err(TrackerError { kind: TrackerErrorKind::Unavailable, message: "Lost.".into() })
                }
                Some(fault) => {
                    known.faults.push_front(fault);
                    work(&mut known)
                }
                None => work(&mut known),
            };
            if let Some(used) = &mut known.used {
                used.remaining = used.remaining.saturating_sub(used.cost);
            }
            Answer { result, used: known.used }
        };
        if self.held.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.arrived.notify_one();
            self.released.notified().await;
        }
        answer
    }
}

/// The same one, for the hub and the test.
pub(crate) struct Handle(pub(crate) std::sync::Arc<Own>);

#[async_trait::async_trait]
impl Tracker for Handle {
    fn describe(&self) -> TrackerInfo {
        TrackerInfo { id: "own", name: "Own", needs_address: false, needs_account: false }
    }

    fn recognise(&self, _: &Access, address: &Url) -> Option<String> {
        let is_here = address.host_str() == Some("issues.example.com");
        address.path_segments()?.next().filter(|_| is_here).map(Into::into)
    }

    async fn person(&self, _: &Access) -> Answer<Person> {
        self.0.answer("person".into(), |_| Ok(Person { id: "me".into(), name: "Me".into() })).await
    }

    async fn issues(&self, _: &Access, ids: &[String]) -> Answer<Issues> {
        let work = |known: &mut Known| {
            let fault = known.faults.pop_front();
            let all = if matches!(fault, Some(Fault::Old)) { &known.before } else { &known.issues };
            let mut found: Vec<_> = all
                .iter()
                .filter(|issue| ids.contains(&issue.id) || ids.contains(&issue.key))
                .cloned()
                .collect();
            let mut failed = Vec::new();
            if let Some(Fault::Failed(id)) = fault {
                found.retain(|issue| issue.id != id);
                failed.push(id);
            }
            Ok(Issues { found, failed })
        };
        self.0.answer(format!("issues {}", ids.join(" ")), work).await
    }

    async fn matching(
        &self,
        _: &Access,
        filters: &[Filter],
        changed_within_ms: Option<i64>,
        page: Option<&str>,
    ) -> Answer<Page> {
        let start: usize = page.map_or(0, |page| page.parse().unwrap());
        let label = filters.first().and_then(|filter| filter.label.clone());
        let work = |known: &mut Known| {
            let fits = |issue: &&Issue| label.as_ref().is_none_or(|label| issue.labels.contains(label));
            let all: Vec<_> = known.issues.iter().filter(fits).cloned().collect();
            let next = (start + PAGE < all.len()).then(|| (start + PAGE).to_string());
            Ok(Page { issues: all.into_iter().skip(start).take(PAGE).collect(), next })
        };
        let within = changed_within_ms.map_or("all".into(), |within| (within / 60_000).to_string());
        self.0.answer(format!("matching {within} {start}"), work).await
    }

    async fn comments(&self, _: &Access, issue: &str) -> Answer<Vec<IssueComment>> {
        let work = |known: &mut Known| {
            let here = known.comments.iter().filter(|(on, _)| on == issue);
            // Newest first, as some trackers do.
            Ok(here.rev().map(|(_, comment)| comment.clone()).collect())
        };
        self.0.answer(format!("comments {issue}"), work).await
    }

    async fn move_issue(&self, _: &Access, issue: &str, to: &Target) -> Answer<IssueState> {
        let mut states: Vec<_> = Progress::ALL.map(|progress| (state(progress), state(progress))).into();
        let review = IssueState { name: "In review".into(), progress: Progress::Started };
        states.push((review.clone(), review));
        let work = |known: &mut Known| {
            let state = pick(&states, to)?.clone();
            known.change(issue, |issue| issue.state = state.clone());
            Ok(state)
        };
        self.0.answer(format!("move {issue} {:?}", to.progress), work).await
    }

    async fn comment(&self, _: &Access, issue: &str, _: &str, text: &str) -> Answer<String> {
        let work = |known: &mut Known| {
            let id = format!("comment-{}", known.comments.len());
            known.comment(issue, &id, "me", text);
            Ok(id)
        };
        self.0.answer(format!("comment {issue}"), work).await
    }
}

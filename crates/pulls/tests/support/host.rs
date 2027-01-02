use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use huxflux_kernel::Used;
use huxflux_pulls::{
    Answer, Author, Changes, Check, CheckState, CodeHost, Comment, Description, Details, FoundRepository,
    HostCapability, HostError, HostErrorKind, Merge, MergeOrder, MergeState, Mergeable, Merging, NewPull,
    PullState, Request, Summary,
};
use huxflux_store::Clock;
use tokio::sync::Notify;

use super::merging::Merges;

const HOST: &str = "code.example";
pub(crate) const URL: &str = "https://code.example";
const HOUR_MS: i64 = 3_600_000;

/// A code host in memory that writes down every request.
pub(crate) struct Host {
    id: &'static str,
    clock: Clock,
    state: Mutex<State>,
    held: AtomicBool,
    arrived: Notify,
    released: Notify,
    merges: Mutex<Merges>,
}

#[derive(Default)]
pub(crate) struct State {
    pulls: BTreeMap<(String, u64), Details>,
    renamed: BTreeMap<String, String>,
    parents: BTreeMap<String, String>,
    requests: Vec<String>,
    /// What the next requests get instead of an answer.
    failures: VecDeque<HostErrorKind>,
    broken: BTreeMap<String, HostErrorKind>,
    /// Answers that were already given are given again.
    late: Option<Vec<Details>>,
    used: BTreeMap<i64, u32>,
}

impl Host {
    pub(crate) fn new(clock: Clock) -> Self {
        Self::at(HOST, clock)
    }

    pub(crate) fn at(id: &'static str, clock: Clock) -> Self {
        Self {
            id,
            clock,
            state: Mutex::default(),
            held: AtomicBool::new(false),
            arrived: Notify::new(),
            released: Notify::new(),
            merges: Mutex::default(),
        }
    }

    /// The next list, or state of a merge, is made at once, but arrives only after `release`.
    pub(crate) fn hold(&self) {
        self.held.store(true, Ordering::SeqCst);
    }

    pub(crate) async fn until_held(&self) {
        self.arrived.notified().await;
    }

    async fn wait_if_held(&self) {
        if self.held.swap(false, Ordering::SeqCst) {
            self.arrived.notify_one();
            self.released.notified().await;
        }
    }

    pub(crate) fn release(&self) {
        self.released.notify_one();
    }

    pub(crate) fn merges(&self) -> MutexGuard<'_, Merges> {
        self.merges.lock().unwrap()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Opens or changes a pull request in `me/app`.
    pub(crate) fn put(&self, details: Details) {
        self.put_in("me/app", details);
    }

    pub(crate) fn put_in(&self, repository: &str, mut details: Details) {
        details.summary.updated_at_ms = self.clock.now().as_millisecond();
        self.state().pulls.insert((repository.into(), details.summary.number), details);
    }

    /// Changes something without a newer date, as when a check ends.
    pub(crate) fn change(&self, number: u64, change: impl FnOnce(&mut Details)) {
        change(self.state().pulls.get_mut(&("me/app".into(), number)).unwrap());
    }

    pub(crate) fn update(&self, number: u64, change: impl FnOnce(&mut Details)) {
        let now_ms = self.clock.now().as_millisecond();
        self.change(number, |details| {
            change(details);
            details.summary.updated_at_ms = now_ms;
        });
    }

    pub(crate) fn close(&self, number: u64, state: PullState) {
        let now_ms = self.clock.now().as_millisecond();
        self.update(number, |details| {
            details.summary.state = state;
            details.summary.closed_at_ms = Some(now_ms);
        });
    }

    pub(crate) fn check(&self, number: u64, name: &str, state: CheckState) {
        self.change(number, |details| {
            details.checks.retain(|check| check.name != name);
            let commit = details.summary.commit.clone();
            details.checks.push(Check { name: name.into(), commit, state, url: None, note: None });
        });
    }

    pub(crate) fn rename(&self, from: &str, to: &str) {
        self.state().renamed.insert(from.into(), to.into());
    }

    pub(crate) fn fork(&self, parent: &str, fork: &str) {
        self.state().parents.insert(fork.into(), parent.into());
    }

    pub(crate) fn fail(&self, kinds: &[HostErrorKind]) {
        self.state().failures.extend(kinds);
    }

    pub(crate) fn break_repository(&self, name: &str, kind: Option<HostErrorKind>) {
        let mut state = self.state();
        match kind {
            Some(kind) => state.broken.insert(name.into(), kind),
            None => state.broken.remove(name),
        };
    }

    pub(crate) fn details_of_now(&self) -> Vec<Details> {
        self.state().pulls.values().cloned().collect()
    }

    /// Answers with these from now on, whatever has changed.
    pub(crate) fn repeat(&self, details: Option<Vec<Details>>) {
        self.state().late = details;
    }

    /// The requests since the last call, such as `changes me/app`.
    pub(crate) fn requests(&self) -> Vec<String> {
        std::mem::take(&mut self.state().requests)
    }

    pub(crate) fn use_up(&self, cost: u32) {
        let hour = self.hour();
        *self.state().used.entry(hour).or_default() += cost;
    }

    /// Of a limit of 1000 in this hour.
    pub(crate) fn used(&self) -> u32 {
        self.state().used.get(&self.hour()).copied().unwrap_or_default()
    }

    fn hour(&self) -> i64 {
        self.clock.now().as_millisecond() / HOUR_MS
    }

    pub(crate) fn answer<T>(
        &self,
        request: String,
        repository: &str,
        find: impl FnOnce(&State) -> (T, u32),
    ) -> Answer<T> {
        let hour = self.hour();
        let mut state = self.state();
        state.requests.push(request);
        let failure = state.failures.pop_front().or_else(|| state.broken.get(repository).copied());
        let found = failure.map_or_else(|| Ok(find(&state)), Err);
        let cost = found.as_ref().map_or(1, |(_, cost)| *cost);
        let used = state.used.entry(hour).or_default();
        *used += cost;
        let remaining = 1000_u32.saturating_sub(*used);
        let used = Used { cost, size: 1000, remaining, resets_at_ms: (hour + 1) * HOUR_MS };
        Answer { result: found.map(|(found, _)| found).map_err(failed), used: Some(used) }
    }
}

pub(crate) fn failed(kind: HostErrorKind) -> HostError {
    HostError { kind, message: "no".into() }
}

#[async_trait::async_trait]
impl CodeHost for Host {
    fn describe(&self) -> Description {
        Description {
            id: self.id.into(),
            name: "Example".into(),
            pull: "change request".into(),
            capabilities: match self.id {
                HOST => vec![
                    HostCapability::Open,
                    HostCapability::SetDraft,
                    HostCapability::AskReviewers,
                    HostCapability::Merge,
                    HostCapability::MergePastRequirements,
                    HostCapability::DeleteLine,
                ],
                _ => vec![HostCapability::Open],
            },
        }
    }

    fn recognise(&self, address: &str) -> Option<String> {
        Some(
            address
                .strip_prefix("https://")?
                .strip_prefix(self.id)?
                .trim_matches('/')
                .trim_end_matches(".git")
                .into(),
        )
    }

    fn recognise_pull(&self, address: &str) -> Option<(String, u64)> {
        let (repository, number) = address.strip_prefix(URL)?.trim_matches('/').split_once("/-/")?;
        Some((repository.into(), number.parse().ok()?))
    }

    fn limit_of(&self, _: Request) -> &'static str {
        "all"
    }

    async fn repository(&self, name: &str) -> Answer<FoundRepository> {
        self.answer(format!("repository {name}"), name, |state| {
            let name = state.renamed.get(name).map_or(name, String::as_str);
            let parent = state.parents.get(name).cloned();
            (FoundRepository { name: name.into(), parent, main_line: "main".into() }, 1)
        })
    }

    async fn open(&self, repository: &str, new: &NewPull) -> Answer<Summary> {
        let name = format!("open {repository} {}:{} {} {}", new.from, new.line, new.base, new.title);
        let now_ms = self.clock.now().as_millisecond();
        let mut made = open(0, &new.line, "c", &self.clock);
        made.summary.from = Some(new.from.clone());
        made.summary.title.clone_from(&new.title);
        made.summary.updated_at_ms = now_ms;
        let answer = self.answer(name, repository, |state| {
            let same = |pull: &&Details| {
                pull.summary.from == made.summary.from
                    && pull.summary.line == new.line
                    && pull.summary.state.is_open()
            };
            if let Some(known) = state.pulls.values().find(same) {
                return (known.summary.clone(), 1);
            }
            made.summary.number = u64::try_from(state.pulls.len()).unwrap() + 1;
            (made.summary.clone(), 1)
        });
        if let Ok(summary) = &answer.result {
            made.summary = summary.clone();
            self.state().pulls.entry((repository.into(), summary.number)).or_insert(made);
        }
        answer
    }

    async fn changes(&self, repository: &str, cursor: Option<&str>) -> Answer<Changes> {
        let since = cursor.map_or(-1, |cursor| cursor.parse().unwrap());
        let answer = self.answer(format!("changes {repository}"), repository, |state| {
            let here = state.pulls.iter().filter(|((name, _), _)| name == repository);
            let summaries: Vec<_> = here.map(|(_, details)| details.summary.clone()).collect();
            let newest = summaries.iter().map(|one| one.updated_at_ms).max().unwrap_or(0);
            let new: Vec<_> = summaries.into_iter().filter(|one| one.updated_at_ms >= since).collect();
            let cost = u32::from(newest > since);
            (Changes { pulls: new, cursor: newest.to_string(), is_complete: true }, cost)
        });
        self.wait_if_held().await;
        answer
    }

    async fn set_draft(&self, _: &str, number: u64, is_draft: bool) -> Answer<Summary> {
        self.drafted(number, is_draft)
    }

    async fn ask_reviewers(&self, repository: &str, number: u64, names: &[String]) -> Answer<()> {
        self.answer(format!("reviewers {number} {}", names.join(" ")), repository, |_| ((), 1))
    }

    async fn merge_state(&self, _: &str, number: u64) -> Answer<MergeState> {
        let answer = self.state_of_merge(number);
        self.wait_if_held().await;
        answer
    }

    async fn merge(&self, _: &str, number: u64, order: &MergeOrder) -> Answer<Merging> {
        self.merged(number, order)
    }

    async fn merging(&self, _: &str, number: u64, ticket: &str) -> Answer<Merging> {
        assert_eq!(ticket, number.to_string());
        self.still_merging(number)
    }

    async fn delete_line(&self, repository: &str, line: &str, commit: &str) -> Answer<()> {
        self.answer(format!("delete {repository} {line} {commit}"), repository, |_| ((), 1))
    }

    async fn details(&self, repository: &str, numbers: &[u64]) -> Answer<Vec<Details>> {
        self.answer(format!("details {repository} {numbers:?}"), repository, |state| {
            if let Some(late) = &state.late {
                return (late.clone(), 1);
            }
            let name = state.renamed.get(repository).map_or(repository, String::as_str);
            let find = |number: &u64| state.pulls.get(&(name.into(), *number)).cloned();
            (numbers.iter().filter_map(find).collect(), 1)
        })
    }
}

/// An open pull request from a line of `me/app`.
pub(crate) fn open(number: u64, line: &str, commit: &str, clock: &Clock) -> Details {
    let summary = Summary {
        number,
        url: format!("{URL}/me/app/-/{number}"),
        title: format!("Change {number}"),
        state: PullState::Open,
        author: "me".into(),
        from: Some("me/app".into()),
        line: line.into(),
        commit: commit.into(),
        base: "main".into(),
        created_at_ms: clock.now().as_millisecond(),
        updated_at_ms: 0,
        closed_at_ms: None,
        lines: None,
    };
    let merge = Merge { mergeable: Mergeable::Unknown, reasons: Vec::new(), note: None, is_queued: false };
    Details {
        summary,
        merge,
        checks: Vec::new(),
        reviews: Vec::new(),
        review_requests: Vec::new(),
        threads: Vec::new(),
        comments: Vec::new(),
    }
}

pub(crate) fn author(name: &str) -> Author {
    Author { name: name.into(), is_own: name == "me", is_trusted: name != "stranger" }
}

pub(crate) fn comment(id: &str, by: &str, clock: &Clock) -> Comment {
    let at_ms = clock.now().as_millisecond();
    Comment { id: id.into(), author: author(by), text: format!("about {id}"), url: String::new(), at_ms }
}

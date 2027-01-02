use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, Error, PullId};
use huxflux_protocol::Lines;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    pulls_checks::{ChecksState, checks_state},
    pulls_code_hosts::PullAddress,
    pulls_host::{
        Check, CheckState, Comment, Description, Details, HostError, Merge, PullState, Reason, Review,
        ReviewRequest, ReviewState, Summary, Thread,
    },
    pulls_merge::UserMerge,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Pull {
    pub id: PullId,
    /// The ID of the code host.
    pub host: String,
    pub repository: String,
    pub number: u64,
    /// Missing until the code host was asked about a pull request that the user linked.
    pub summary: Option<Summary>,
    pub merge: Option<Merge>,
    pub checks: ChecksState,
    /// The last merge that the user asked for from here, unless it came to nothing.
    pub user_merge: Option<UserMerge>,
    /// The agents that work on it.
    pub links: Vec<Link>,
    /// Why someone has to look at it. Empty if nobody has to.
    pub attention: Vec<Reason>,
    /// Who still has to review it. The user does if one of them has `is_own`. Empty once it is closed.
    pub review_requests: Vec<ReviewRequest>,
    /// How old this is.
    pub read_at_ms: Option<i64>,
    /// Why it can't be read now.
    pub problem: Option<Trouble>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct PullDetails {
    pub pull: Pull,
    pub checks: Vec<Check>,
    pub reviews: Vec<Review>,
    pub threads: Vec<Thread>,
    pub comments: Vec<Comment>,
    /// What agents weren't told. The user can pass it on.
    pub held: Vec<Held>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = HeldNews)]
pub struct Held {
    pub agent: AgentId,
    /// `review:` or `comment:` and its ID, or `check:` with the commit and its name.
    pub item: String,
    pub reason: HeldReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = HeldNewsReason)]
pub enum HeldReason {
    /// Written with the user's account while an agent worked, so it can be the agent's own.
    MaybeOwn,
    /// The author has no rights in the repository.
    Stranger,
    /// It came while the user had such news turned off.
    TurnedOff,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = PullLink)]
pub struct Link {
    pub agent: AgentId,
    /// Otherwise it was found from what the agent published.
    pub is_by_user: bool,
}

/// Something that keeps the hub from asking a code host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = CodeHostTrouble)]
pub struct Trouble {
    pub code: String,
    pub message: String,
}

impl From<&HostError> for Trouble {
    fn from(error: &HostError) -> Self {
        Self { code: error.kind.code().into(), message: error.message.clone() }
    }
}

/// A code host and how the hub gets on with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = CodeHost)]
pub struct HostState {
    #[serde(flatten)]
    pub host: Description,
    pub problem: Option<Trouble>,
    /// Nothing is asked before this.
    pub waits_until_ms: Option<i64>,
    /// The user asked for a check, and the host hasn't answered yet.
    pub is_checking: bool,
    /// Repositories that can't be read, by name.
    pub repositories: BTreeMap<String, Trouble>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Wanted {
    #[default]
    No,
    InBackground,
    ByUser,
}

/// A pull request as it is saved.
#[derive(Clone, Debug)]
pub(crate) struct PullRecord {
    pub(crate) id: PullId,
    pub(crate) host: String,
    pub(crate) repository: String,
    pub(crate) number: u64,
    pub(crate) summary: Option<Summary>,
    pub(crate) details: Option<Details>,
    pub(crate) read_at_ms: Option<i64>,
    pub(crate) commit_at_ms: i64,
    pub(crate) wanted: Wanted,
    pub(crate) problem: Option<Trouble>,
}

impl PullRecord {
    pub(crate) fn new(address: PullAddress) -> Self {
        let PullAddress { host, repository, number } = address;
        Self {
            id: PullId::generate(),
            host,
            repository,
            number,
            summary: None,
            details: None,
            read_at_ms: None,
            commit_at_ms: 0,
            wanted: Wanted::No,
            problem: None,
        }
    }

    /// False if it is older than what is known. An answer can arrive late, or twice.
    pub(crate) fn update(&mut self, summary: &Summary, now_ms: i64) -> bool {
        let is_older = |known: &Summary| {
            // Nothing opens it again after a merge, and the merge can be known before the host gives it a date.
            let is_undone = known.state == PullState::Merged && summary.state != PullState::Merged;
            is_undone || known.updated_at_ms > summary.updated_at_ms
        };
        if self.summary.as_ref().is_some_and(is_older) {
            return false;
        }
        if self.summary.as_ref().is_none_or(|known| known.commit != summary.commit) {
            self.commit_at_ms = now_ms;
        }
        let lines = summary.lines.or_else(|| self.summary.as_ref()?.lines);
        self.summary = Some(Summary { lines, ..summary.clone() });
        true
    }

    pub(crate) fn is_open(&self) -> bool {
        self.summary.as_ref().is_none_or(|summary| summary.state.is_open())
    }

    pub(crate) fn view(self, links: Vec<Link>, user_merge: Option<UserMerge>) -> PullDetails {
        let open = self.details.as_ref().filter(|_| self.is_open());
        let attention = open.map(attention).unwrap_or_default();
        let review_requests = open.map(|details| details.review_requests.clone()).unwrap_or_default();
        let checks = checks_state(self.summary.as_ref(), self.details.as_ref());
        let details = self.details;
        let pull = Pull {
            id: self.id,
            host: self.host,
            repository: self.repository,
            number: self.number,
            summary: self.summary,
            merge: details.as_ref().map(|details| details.merge.clone()),
            checks,
            user_merge,
            links,
            attention,
            review_requests,
            read_at_ms: self.read_at_ms,
            problem: self.problem,
        };
        let Some(Details { checks, reviews, threads, comments, .. }) = details else {
            let (checks, reviews, threads, comments) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            return PullDetails { pull, checks, reviews, threads, comments, held: Vec::new() };
        };
        PullDetails { pull, checks, reviews, threads, comments, held: Vec::new() }
    }
}

fn attention(details: &Details) -> Vec<Reason> {
    let mut decisions = BTreeMap::new();
    for review in &details.reviews {
        // The last decision of each person counts. A comment after it changes nothing.
        if !matches!(review.state, ReviewState::Commented | ReviewState::Unknown) {
            decisions.insert(&review.author.name, review.state);
        }
    }
    let has = |reason| details.merge.reasons.contains(&reason);
    let changes_requested = decisions.values().any(|state| *state == ReviewState::ChangesRequested);
    let reasons = [
        (Reason::Conflicts, has(Reason::Conflicts)),
        (Reason::ChecksFailing, details.checks.iter().any(|check| check.state == CheckState::Failed)),
        (Reason::ChangesRequested, changes_requested || has(Reason::ChangesRequested)),
        (Reason::ThreadsOpen, details.threads.iter().any(|thread| !thread.is_resolved)),
    ];
    reasons.into_iter().filter(|(_, is_so)| *is_so).map(|(reason, _)| reason).collect()
}

pub(crate) fn pull_not_found() -> Error {
    Error::not_found("pull_not_found", "There is no such pull request.")
}

impl Summary {
    #[must_use]
    pub fn with_lines(self, added: u64, removed: u64) -> Self {
        Self { lines: Some(Lines { added, removed }), ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pulls_host::{Author, Mergeable};

    fn summary(commit: &str, updated_at_ms: i64) -> Summary {
        Summary {
            number: 1,
            url: String::new(),
            title: String::new(),
            state: PullState::Open,
            author: String::new(),
            from: None,
            line: "a".into(),
            commit: commit.into(),
            base: "main".into(),
            created_at_ms: 0,
            updated_at_ms,
            closed_at_ms: None,
            lines: None,
        }
    }

    fn record() -> PullRecord {
        PullRecord::new(PullAddress { host: "h".into(), repository: "r".into(), number: 1 })
    }

    #[test]
    fn an_answer_without_lines_keeps_the_known_ones() {
        let lines = |added| Some(Lines { added, removed: 1 });
        let mut record = record();
        for (commit, said, expected) in
            [("1", None, None), ("1", lines(3), lines(3)), ("2", None, lines(3)), ("2", lines(4), lines(4))]
        {
            record.update(&Summary { lines: said, ..summary(commit, 5) }, 100);
            assert_eq!(record.summary.as_ref().unwrap().lines, expected);
        }
    }

    #[test]
    fn an_older_answer_changes_nothing() {
        let mut record = record();
        assert!(record.update(&summary("1", 5), 100));
        assert!(!record.update(&summary("0", 4), 200));
        assert_eq!((record.summary.as_ref().unwrap().commit.as_str(), record.commit_at_ms), ("1", 100));
        assert!(record.update(&summary("1", 6), 300));
        assert_eq!(record.commit_at_ms, 100, "still the same commit");
        assert!(record.update(&summary("2", 6), 400));
        assert_eq!(record.commit_at_ms, 400);

        let merged = Summary { state: PullState::Merged, ..summary("2", 6) };
        assert!(record.update(&merged, 500));
        assert!(!record.update(&summary("2", 9), 600), "nothing opens it again");
    }

    #[test]
    fn all_checks_together_are_one_word() {
        use CheckState::{Cancelled, Failed, Passed, Pending, Skipped, Unknown};
        let check = |state| Check { name: "t".into(), commit: "1".into(), state, url: None, note: None };
        let state = |states: &[CheckState], commit| {
            let mut record = record();
            record.update(&summary(commit, 5), 100);
            let merge =
                Merge { mergeable: Mergeable::Yes, reasons: Vec::new(), note: None, is_queued: false };
            let checks = states.iter().copied().map(check).collect();
            let (reviews, threads, comments) = (Vec::new(), Vec::new(), Vec::new());
            let (summary, review_requests) = (summary("1", 5), Vec::new());
            record.details =
                Some(Details { summary, merge, checks, reviews, review_requests, threads, comments });
            record.view(Vec::new(), None).pull.checks
        };
        assert_eq!(state(&[], "1"), ChecksState::None);
        assert_eq!(state(&[Passed, Skipped], "1"), ChecksState::Passed);
        assert_eq!(state(&[Passed, Pending], "1"), ChecksState::Running);
        assert_eq!(state(&[Passed, Unknown], "1"), ChecksState::Running);
        assert_eq!(state(&[Pending, Failed], "1"), ChecksState::Failed);
        assert_eq!(state(&[Passed, Cancelled], "1"), ChecksState::Failed);
        assert_eq!(state(&[Passed], "2"), ChecksState::Running, "those are of an older commit");
    }

    fn review(name: &str, state: ReviewState) -> Review {
        let author = Author { name: name.into(), is_own: false, is_trusted: true };
        Review { id: String::new(), author, state, text: String::new(), url: String::new(), at_ms: 0 }
    }

    #[test]
    fn someone_has_to_look_only_while_something_is_wrong() {
        let mut record = record();
        record.update(&summary("1", 5), 100);
        let reasons = |record: &PullRecord| record.clone().view(Vec::new(), None).pull.attention;
        assert_eq!(reasons(&record), []);
        let merge = Merge {
            mergeable: Mergeable::No,
            reasons: vec![Reason::Conflicts],
            note: None,
            is_queued: false,
        };
        let check =
            Check { name: "t".into(), commit: "1".into(), state: CheckState::Failed, url: None, note: None };
        let thread =
            Thread { id: "t".into(), is_resolved: false, file: None, line: None, comments: Vec::new() };
        let asked = ReviewRequest { name: Some("me".into()), is_own: true, is_team: false };
        let mut details = Details {
            summary: summary("1", 5),
            merge,
            checks: vec![check],
            reviews: vec![
                review("ann", ReviewState::ChangesRequested),
                review("ann", ReviewState::Commented),
            ],
            review_requests: vec![asked.clone()],
            threads: vec![thread],
            comments: Vec::new(),
        };
        record.details = Some(details.clone());
        let all = [Reason::Conflicts, Reason::ChecksFailing, Reason::ChangesRequested, Reason::ThreadsOpen];
        assert_eq!(reasons(&record), all);
        let requests = |record: &PullRecord| record.clone().view(Vec::new(), None).pull.review_requests;
        assert_eq!(requests(&record), [asked]);

        details.merge.reasons.clear();
        details.checks[0].state = CheckState::Passed;
        details.reviews.push(review("ann", ReviewState::Approved));
        details.threads[0].is_resolved = true;
        let failing = record.clone();
        record.details = Some(details);
        assert_eq!(reasons(&record), []);

        let mut closed = failing;
        closed.summary.as_mut().unwrap().state = PullState::Closed;
        assert_eq!(reasons(&closed), []);
        assert_eq!(requests(&closed), [], "nobody has to review it any more");
    }
}

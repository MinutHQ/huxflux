use std::{collections::BTreeMap, sync::Arc};

use huxflux_kernel::{AgentId, Error, PullId, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::watch::Receiver;
use utoipa::ToSchema;

use crate::pulls_host::{
    Check, CheckState, CodeHost, Comment, Description, Details, HostError, Merge, Reason, Review,
    ReviewState, Summary, Thread,
};

/// The code hosts of this hub. Each has one sign-in.
#[derive(Clone, Default)]
pub struct CodeHosts {
    own: Vec<Arc<dyn CodeHost>>,
    added: Option<Receiver<Vec<Arc<dyn CodeHost>>>>,
}

impl CodeHosts {
    pub fn new(hosts: Vec<Arc<dyn CodeHost>>) -> Self {
        Self { own: hosts, added: None }
    }

    /// More of them, which can change at any time. They can't take the place of one that is there.
    #[must_use]
    pub fn with_added(self, added: Receiver<Vec<Arc<dyn CodeHost>>>) -> Self {
        Self { added: Some(added), ..self }
    }

    pub(crate) fn all(&self) -> Vec<Arc<dyn CodeHost>> {
        let added = self.added.as_ref().map(|added| added.borrow().clone()).unwrap_or_default();
        let is_new =
            |host: &Arc<dyn CodeHost>| !self.own.iter().any(|own| own.describe().id == host.describe().id);
        self.own.iter().cloned().chain(added.into_iter().filter(is_new)).collect()
    }

    /// Returns once there are others. Never if that can't happen.
    pub(crate) async fn changed(&mut self) {
        if let Some(added) = &mut self.added
            && added.changed().await.is_ok()
        {
            return;
        }
        std::future::pending::<()>().await;
    }

    pub(crate) fn recognise(&self, address: &str) -> Option<(String, String)> {
        self.all().iter().find_map(|host| Some((host.describe().id, host.recognise(address)?)))
    }

    /// From the address of a pull request's page.
    pub fn find(&self, url: &str) -> Result<PullAddress> {
        let find = |host: &Arc<dyn CodeHost>| {
            let (repository, number) = host.recognise_pull(url.trim())?;
            Some(PullAddress { host: host.describe().id, repository, number })
        };
        let unknown = || Error::invalid("unknown_address", "This isn't a pull request on a known code host.");
        self.all().iter().find_map(find).ok_or_else(unknown)
    }

    pub(crate) fn describe(&self) -> Vec<Description> {
        self.all().iter().map(|host| host.describe()).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullAddress {
    pub host: String,
    pub repository: String,
    pub number: u64,
}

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
    /// The agents that work on it.
    pub links: Vec<Link>,
    /// Why someone has to look at it. Empty if nobody has to.
    pub attention: Vec<Reason>,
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
    /// `review:` or `comment:` and its ID.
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
        if self.summary.as_ref().is_some_and(|known| known.updated_at_ms > summary.updated_at_ms) {
            return false;
        }
        if self.summary.as_ref().is_none_or(|known| known.commit != summary.commit) {
            self.commit_at_ms = now_ms;
        }
        self.summary = Some(summary.clone());
        true
    }

    pub(crate) fn is_open(&self) -> bool {
        self.summary.as_ref().is_none_or(|summary| summary.state.is_open())
    }

    pub(crate) fn view(self, links: Vec<Link>) -> PullDetails {
        let attention = self.details.as_ref().filter(|_| self.is_open()).map(attention).unwrap_or_default();
        let details = self.details;
        let pull = Pull {
            id: self.id,
            host: self.host,
            repository: self.repository,
            number: self.number,
            summary: self.summary,
            merge: details.as_ref().map(|details| details.merge.clone()),
            links,
            attention,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pulls_host::{Author, Mergeable, PullState};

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
        }
    }

    fn record() -> PullRecord {
        PullRecord::new(PullAddress { host: "h".into(), repository: "r".into(), number: 1 })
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
    }

    fn review(name: &str, state: ReviewState) -> Review {
        let author = Author { name: name.into(), is_own: false, is_trusted: true };
        Review { id: String::new(), author, state, text: String::new(), url: String::new(), at_ms: 0 }
    }

    #[test]
    fn someone_has_to_look_only_while_something_is_wrong() {
        let mut record = record();
        record.update(&summary("1", 5), 100);
        let reasons = |record: &PullRecord| record.clone().view(Vec::new()).pull.attention;
        assert_eq!(reasons(&record), []);
        let merge = Merge { mergeable: Mergeable::No, reasons: vec![Reason::Conflicts], note: None };
        let check =
            Check { name: "t".into(), commit: "1".into(), state: CheckState::Failed, url: None, note: None };
        let thread =
            Thread { id: "t".into(), is_resolved: false, file: None, line: None, comments: Vec::new() };
        let mut details = Details {
            summary: summary("1", 5),
            merge,
            checks: vec![check],
            reviews: vec![
                review("ann", ReviewState::ChangesRequested),
                review("ann", ReviewState::Commented),
            ],
            threads: vec![thread],
            comments: Vec::new(),
        };
        record.details = Some(details.clone());
        let all = [Reason::Conflicts, Reason::ChecksFailing, Reason::ChangesRequested, Reason::ThreadsOpen];
        assert_eq!(reasons(&record), all);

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
    }
}

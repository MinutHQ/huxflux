//! What the code host in memory does with drafts, reviews and merges.

use std::collections::BTreeMap;

use huxflux_pulls::{
    Answer, Blocker, HostErrorKind, MergeMethod, MergeOrder, MergeState, Merging, PullState, Reason, Summary,
};

use super::host::Host;

/// What stands in the way of one, as the host knows it.
#[derive(Clone, Default)]
pub(crate) struct Rules {
    pub(crate) blockers: Vec<Blocker>,
    pub(crate) may_skip: bool,
    pub(crate) is_queued: bool,
    /// How often it says that it is still merging.
    pub(crate) pending: usize,
}

#[derive(Default)]
pub(crate) struct Merges {
    rules: BTreeMap<u64, Rules>,
    /// The next answer is lost after it did what was asked.
    is_lost: bool,
    /// Pushed right before the next merge.
    pushed: Option<String>,
}

pub(crate) fn blocker(reason: Reason, name: Option<&str>) -> Blocker {
    Blocker { reason, name: name.map(Into::into), note: None, can_skip: reason != Reason::Conflicts }
}

impl Host {
    pub(crate) fn rules(&self, number: u64, change: impl FnOnce(&mut Rules)) {
        change(self.merges().rules.entry(number).or_default());
    }

    pub(crate) fn lose_answer(&self) {
        self.merges().is_lost = true;
    }

    pub(crate) fn push_before_merge(&self, commit: &str) {
        self.merges().pushed = Some(commit.into());
    }

    fn found(&self, number: u64) -> Summary {
        let all = self.details_of_now();
        all.into_iter().find(|pull| pull.summary.number == number).unwrap().summary
    }

    pub(crate) fn drafted(&self, number: u64, is_draft: bool) -> Answer<Summary> {
        let name = format!("draft {number} {is_draft}");
        let mut answer = self.answer(name, "me/app", |_| ((), 1));
        if answer.result.is_ok() {
            let state = if is_draft { PullState::Draft } else { PullState::Open };
            self.update(number, |details| details.summary.state = state);
        }
        Answer { used: answer.used.take(), result: answer.result.map(|()| self.found(number)) }
    }

    pub(crate) fn state_of_merge(&self, number: u64) -> Answer<MergeState> {
        let Rules { blockers, may_skip, is_queued, .. } =
            self.merges().rules.get(&number).cloned().unwrap_or_default();
        let answer = self.answer(format!("merge state {number}"), "me/app", |_| ((), 1));
        let state = |()| MergeState {
            summary: self.found(number),
            methods: vec![MergeMethod::Squash, MergeMethod::Merge],
            usual: Some(MergeMethod::Squash),
            blockers,
            may_skip,
            is_queued,
            deletes_line: false,
        };
        Answer { result: answer.result.map(state), used: answer.used }
    }

    pub(crate) fn merged(&self, number: u64, order: &MergeOrder) -> Answer<Merging> {
        let how = if order.skip_requirements { " past the rules" } else { "" };
        let name = format!("merge {number} {} {:?}{how}", order.commit, order.method);
        let mut answer = self.answer(name, "me/app", |_| (Merging::Merged, 1));
        if answer.result.is_err() {
            return answer;
        }
        if let Some(commit) = self.merges().pushed.take() {
            self.update(number, |details| details.summary.commit = commit);
        }
        let rules = self.merges().rules.get(&number).cloned().unwrap_or_default();
        answer.result = if self.found(number).commit != order.commit {
            Err(super::host::failed(HostErrorKind::Outdated))
        } else if order.skip_requirements && !rules.may_skip {
            Err(super::host::failed(HostErrorKind::NotAllowed))
        } else if !order.skip_requirements
            && rules.blockers.iter().any(|one| one.reason == Reason::MergeQueue)
        {
            self.rules(number, |rules| rules.is_queued = true);
            Ok(Merging::Queued)
        } else if !order.skip_requirements && !rules.blockers.is_empty() {
            Err(super::host::failed(HostErrorKind::Conflict))
        } else if rules.pending > 0 {
            Ok(Merging::Pending(number.to_string()))
        } else {
            self.close(number, PullState::Merged);
            Ok(Merging::Merged)
        };
        if std::mem::take(&mut self.merges().is_lost) {
            answer.result = Err(super::host::failed(HostErrorKind::Unavailable));
        }
        answer
    }

    pub(crate) fn still_merging(&self, number: u64) -> Answer<Merging> {
        let mut answer = self.answer(format!("merging {number}"), "me/app", |_| (Merging::Merged, 1));
        let left = self.merges().rules.get(&number).map_or(0, |rules| rules.pending);
        if left > 1 {
            self.rules(number, |rules| rules.pending -= 1);
            answer.result = answer.result.map(|_| Merging::Pending(number.to_string()));
        } else if answer.result.is_ok() {
            self.close(number, PullState::Merged);
        }
        answer
    }
}

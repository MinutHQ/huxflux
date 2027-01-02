//! Which changes of a pull request an outside agent hears of.

use huxflux_pulls::{Check, CheckState, PullDetails, PullState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Open,
    Merged,
    Closed,
}

impl Stage {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Merged => "merged",
            Self::Closed => "closed",
        }
    }

    pub(crate) fn read(name: &str) -> Self {
        match name {
            "merged" => Self::Merged,
            "closed" => Self::Closed,
            _ => Self::Open,
        }
    }
}

/// How the checks of a commit went, once that is clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ran {
    Passed,
    Failed,
}

impl Ran {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }

    pub(crate) fn read(name: &str) -> Self {
        if name == "failed" { Self::Failed } else { Self::Passed }
    }

    /// One failure is enough. They have passed only when none is still awaited or was cancelled.
    fn of(checks: &[Check]) -> Option<Self> {
        let is = |state| checks.iter().any(|check| check.state == state);
        if is(CheckState::Failed) {
            Some(Self::Failed)
        } else if is(CheckState::Passed)
            && checks.iter().all(|check| matches!(check.state, CheckState::Passed | CheckState::Skipped))
        {
            Some(Self::Passed)
        } else {
            None
        }
    }
}

/// What an outside agent knows about a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Known {
    pub(crate) stage: Stage,
    /// The commit, and how its checks went.
    pub(crate) checks: Option<(String, Ran)>,
}

impl Known {
    /// From when it was opened.
    pub(crate) const NEW: Self = Self { stage: Stage::Open, checks: None };

    /// What it knows once it was told everything up to now. A result that isn't clear any more stays, so that
    /// repeating the checks without a change is no news.
    pub(crate) fn updated(&self, now: &PullDetails) -> Self {
        let Some(summary) = &now.pull.summary else { return self.clone() };
        let stage = match summary.state {
            PullState::Draft | PullState::Open => Stage::Open,
            PullState::Merged => Stage::Merged,
            PullState::Closed => Stage::Closed,
        };
        let of_newest: Vec<_> =
            now.checks.iter().filter(|check| check.commit == summary.commit).cloned().collect();
        let ran = Ran::of(&of_newest).filter(|_| stage == Stage::Open);
        let checks = ran.map(|ran| (summary.commit.clone(), ran)).or_else(|| self.checks.clone());
        Self { stage, checks }
    }

    /// The events that lead from this to `next`.
    pub(crate) fn news(&self, next: &Self) -> Vec<&'static str> {
        let mut news = Vec::new();
        if self.checks != next.checks {
            news.extend(next.checks.as_ref().map(|(_, ran)| match ran {
                Ran::Passed => "pull_request.checks_passed",
                Ran::Failed => "pull_request.checks_failed",
            }));
        }
        if self.stage != next.stage {
            news.extend(match next.stage {
                Stage::Open => None,
                Stage::Merged => Some("pull_request.merged"),
                Stage::Closed => Some("pull_request.closed"),
            });
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_have_passed_only_when_all_of_them_say_so() {
        use CheckState::{Cancelled, Failed, Passed, Pending, Skipped, Unknown};
        let of = |states: &[CheckState]| {
            let check = |state: &CheckState| Check {
                name: "test".into(),
                commit: "1".into(),
                state: *state,
                url: None,
                note: None,
            };
            Ran::of(&states.iter().map(check).collect::<Vec<_>>())
        };
        assert_eq!(of(&[Passed, Skipped]), Some(Ran::Passed));
        assert_eq!(of(&[Pending, Failed]), Some(Ran::Failed));
        for unclear in [&[][..], &[Skipped], &[Passed, Pending], &[Passed, Cancelled], &[Passed, Unknown]] {
            assert_eq!(of(unclear), None, "{unclear:?}");
        }
    }

    #[test]
    fn a_result_is_news_once_for_each_commit() {
        let known = |commit: &str, ran| Known { checks: Some((commit.into(), ran)), ..Known::NEW };
        let first = known("1", Ran::Passed);
        assert_eq!(first.news(&first), [""; 0]);
        assert_eq!(first.news(&known("2", Ran::Passed)), ["pull_request.checks_passed"]);
        assert_eq!(first.news(&known("1", Ran::Failed)), ["pull_request.checks_failed"]);
        let closed = Known { stage: Stage::Closed, ..first.clone() };
        assert_eq!((first.news(&closed), closed.news(&first)), (vec!["pull_request.closed"], vec![]));
    }
}

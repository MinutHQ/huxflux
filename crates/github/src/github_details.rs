//! Translates what GitHub says about pull requests.

use huxflux_kernel::Used;
use huxflux_pulls::{
    Author, Check, CheckState, Comment, Details, HostError, HostErrorKind, Merge, Mergeable, PullState,
    Reason, Review, ReviewRequest, ReviewState, Summary, Thread,
};
use jiff::Timestamp;
use serde_json::Value;

use crate::{
    github_changes::NOBODY,
    github_program::unavailable,
    github_query::{
        Answered, Brief, Context, Conversation, Limit, List, Problem, Pull, Requested, Reviewed, Rollup, Said,
    },
};

impl Answered {
    pub(crate) fn used(&self) -> Option<Used> {
        self.data.as_ref()?.rate_limit.as_ref().map(Limit::used)
    }

    /// A pull request that doesn't exist is left out. Any other missing one is an error, or it would look deleted.
    pub(crate) fn into_details(self) -> Result<Vec<Details>, HostError> {
        let Self { data, errors } = self;
        let mut all = Vec::new();
        let repository = data.and_then(|data| data.repository);
        let is_known = repository.is_some();
        for (name, pull) in repository.into_iter().flatten() {
            let is_about = |error: &&Problem, field: &str| {
                let mut path = error.path.iter().filter_map(Value::as_str);
                path.any(|part| part == name) && path.any(|part| part == field)
            };
            let hidden = errors.iter().find(|error| is_about(error, "statusCheckRollup"));
            if let Some(pull) = pull {
                all.push(pull.into_details(hidden.map(|error| error.message.clone())));
            } else if let Some(error) = errors.iter().find(|error| {
                let is_this = error.path.iter().any(|part| part.as_str() == Some(&name));
                is_this && error.kind != "NOT_FOUND"
            }) {
                return Err(error.meaning());
            }
        }
        match errors.first() {
            Some(error) if !is_known => Err(error.meaning()),
            None if !is_known => Err(unavailable("GitHub sent an empty answer.")),
            _ => Ok(all),
        }
    }
}

impl Limit {
    pub(crate) fn used(&self) -> Used {
        let Self { cost, size, remaining, reset_at } = *self;
        Used { cost, size, remaining, resets_at_ms: reset_at.as_millisecond() }
    }
}

impl Problem {
    pub(crate) fn is_about(&self, field: &str) -> bool {
        self.path.iter().any(|part| part.as_str() == Some(field))
    }

    /// Of a change, which can be impossible as things are.
    pub(crate) fn refusal(&self) -> HostError {
        let mut error = self.meaning();
        if matches!(self.kind.as_str(), "UNPROCESSABLE" | "STALE_DATA") {
            error.kind = HostErrorKind::Conflict;
        }
        error
    }

    pub(crate) fn meaning(&self) -> HostError {
        let kind = match self.kind.as_str() {
            "NOT_FOUND" => HostErrorKind::NotFound,
            "FORBIDDEN" | "INSUFFICIENT_SCOPES" => HostErrorKind::NotAllowed,
            _ => HostErrorKind::Unavailable,
        };
        HostError { kind, message: format!("GitHub says: {}", self.message) }
    }
}

impl Brief {
    pub(crate) fn summary(&self) -> Summary {
        let state = match (self.state.as_str(), self.is_draft) {
            ("MERGED", _) => PullState::Merged,
            ("CLOSED", _) => PullState::Closed,
            (_, true) => PullState::Draft,
            (_, false) => PullState::Open,
        };
        let from = self.head_repository.as_ref();
        Summary {
            number: self.number,
            url: self.url.clone(),
            title: self.title.clone(),
            state,
            author: self.author.as_ref().map_or_else(|| NOBODY.into(), |author| author.login.clone()),
            from: from.map(|repository| repository.name_with_owner.to_ascii_lowercase()),
            line: self.head_ref_name.clone(),
            commit: self.head_ref_oid.clone(),
            base: self.base_ref_name.clone(),
            created_at_ms: self.created_at.as_millisecond(),
            updated_at_ms: self.updated_at.as_millisecond(),
            closed_at_ms: self.closed_at.map(Timestamp::as_millisecond),
            lines: None,
        }
        .with_lines(self.additions, self.deletions)
    }
}

impl Pull {
    fn into_details(mut self, hidden_checks: Option<String>) -> Details {
        let commit = std::mem::take(&mut self.commits.nodes).into_iter().flatten().next();
        let (oid, rollup) =
            commit.map(|node| (node.commit.oid, node.commit.status_check_rollup)).unwrap_or_default();
        let merge = self.merge(rollup.as_ref().map(|rollup| rollup.state.as_str()));
        let mut checks = rollup.map(|rollup| rollup.checks(&oid)).unwrap_or_default();
        if let Some(message) = hidden_checks {
            checks.push(unknown_check("Checks", &oid, message));
        }
        let summary = self.brief.summary();
        let reviews = self.reviews.into_iter().flat_map(List::all);
        Details {
            summary,
            merge,
            checks,
            // Its author is still writing a review without a time.
            reviews: reviews.filter(|review| review.submitted_at.is_some()).map(Into::into).collect(),
            review_requests: self.review_requests.into_iter().flat_map(List::all).map(Into::into).collect(),
            threads: self.review_threads.all().map(Into::into).collect(),
            comments: visible(self.comments),
        }
    }

    fn merge(&self, checks: Option<&str>) -> Merge {
        let is_queued = self.is_in_merge_queue;
        let of = |mergeable, reasons, note| Merge { mergeable, reasons, note, is_queued };
        let note = |text: &str| Some(text.to_owned());
        let because = |reason, note| of(Mergeable::No, vec![reason], note);
        if self.mergeable == "CONFLICTING" {
            return because(Reason::Conflicts, None);
        }
        if self.brief.is_draft {
            return because(Reason::Draft, None);
        }
        match self.merge_state_status.as_str() {
            "CLEAN" | "HAS_HOOKS" | "UNSTABLE" => of(Mergeable::Yes, Vec::new(), None),
            "DIRTY" => because(Reason::Conflicts, None),
            "BEHIND" => because(Reason::Behind, None),
            "BLOCKED" => {
                let reasons = [
                    (self.review_decision.as_deref() == Some("CHANGES_REQUESTED"), Reason::ChangesRequested),
                    (self.review_decision.as_deref() == Some("REVIEW_REQUIRED"), Reason::ReviewNeeded),
                    (matches!(checks, Some("FAILURE" | "ERROR")), Reason::ChecksFailing),
                    (matches!(checks, Some("PENDING" | "EXPECTED")), Reason::ChecksPending),
                ];
                let reasons: Vec<_> =
                    reasons.into_iter().filter(|(is_so, _)| *is_so).map(|(_, why)| why).collect();
                if reasons.is_empty() {
                    return because(Reason::Other, note("BLOCKED"));
                }
                of(Mergeable::No, reasons, None)
            }
            "DRAFT" => because(Reason::Draft, None),
            other => of(Mergeable::Unknown, Vec::new(), note(other)),
        }
    }
}

impl Rollup {
    fn checks(self, commit: &str) -> Vec<Check> {
        let more = self.contexts.total.saturating_sub(self.contexts.nodes.len());
        let mut checks: Vec<_> = self.contexts.all().map(|context| context.check(commit)).collect();
        if more > 0 {
            checks.push(unknown_check(
                &format!("{more} more"),
                commit,
                format!("All together: {}", self.state),
            ));
        }
        checks
    }
}

fn unknown_check(name: &str, commit: &str, note: String) -> Check {
    Check {
        name: name.into(),
        commit: commit.into(),
        state: CheckState::Unknown,
        url: None,
        note: Some(note),
    }
}

impl Context {
    /// As the settings of a repository name it.
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::CheckRun { name, .. } => name,
            Self::Status { context, .. } => context,
            Self::Other => "",
        }
    }

    pub(crate) const fn is_required(&self) -> bool {
        match self {
            Self::CheckRun { is_required, .. } | Self::Status { is_required, .. } => *is_required,
            Self::Other => true,
        }
    }

    pub(crate) fn check(self, commit: &str) -> Check {
        let (name, word, url) = match self {
            Self::CheckRun { name, status, conclusion, details_url, check_suite, .. } => {
                let run = check_suite.and_then(|suite| suite.workflow_run);
                // Different workflows can have a job of the same name.
                let name = run.map_or(name.clone(), |run| format!("{} / {name}", run.workflow.name));
                (name, conclusion.filter(|_| status == "COMPLETED").unwrap_or(status), details_url)
            }
            Self::Status { context, state, target_url, .. } => (context, state, target_url),
            Self::Other => return unknown_check("Check", commit, "A new kind of check".into()),
        };
        let state = match word.as_str() {
            "QUEUED" | "IN_PROGRESS" | "WAITING" | "PENDING" | "REQUESTED" | "EXPECTED" => {
                CheckState::Pending
            }
            "SUCCESS" => CheckState::Passed,
            "FAILURE" | "ERROR" | "TIMED_OUT" | "STARTUP_FAILURE" => CheckState::Failed,
            "CANCELLED" => CheckState::Cancelled,
            "SKIPPED" | "NEUTRAL" => CheckState::Skipped,
            _ => CheckState::Unknown,
        };
        let note = (state == CheckState::Unknown).then_some(word);
        Check { name, commit: commit.into(), state, url, note }
    }
}

impl Said {
    fn author(&mut self) -> Author {
        let is_app = self.author.as_ref().is_some_and(|author| author.kind == "Bot");
        let has_a_say = matches!(self.author_association.as_str(), "OWNER" | "MEMBER" | "COLLABORATOR");
        Author {
            name: self.author.take().map_or_else(|| NOBODY.into(), |author| author.login),
            is_own: self.viewer_did_author,
            is_trusted: is_app || has_a_say,
        }
    }
}

fn visible(comments: List<Said>) -> Vec<Comment> {
    comments.all().filter(|comment| !comment.is_minimized).map(Into::into).collect()
}

impl From<Said> for Comment {
    fn from(mut said: Said) -> Self {
        let author = said.author();
        Self { id: said.id, author, text: said.body, url: said.url, at_ms: said.created_at.as_millisecond() }
    }
}

impl From<Requested> for ReviewRequest {
    fn from(Requested { requested_reviewer: who }: Requested) -> Self {
        // Everyone can see people, so one that is hidden is a team.
        let is_team = who.as_ref().is_none_or(|who| who.kind == "Team");
        let is_own = who.as_ref().is_some_and(|who| who.is_viewer);
        Self { name: who.and_then(|who| who.login), is_own, is_team }
    }
}

impl From<Reviewed> for Review {
    fn from(review: Reviewed) -> Self {
        let state = match review.state.as_str() {
            "APPROVED" => ReviewState::Approved,
            "CHANGES_REQUESTED" => ReviewState::ChangesRequested,
            "COMMENTED" => ReviewState::Commented,
            "DISMISSED" => ReviewState::Dismissed,
            _ => ReviewState::Unknown,
        };
        let at = review.submitted_at.unwrap_or(review.said.created_at);
        let Comment { id, author, text, url, .. } = review.said.into();
        Self { id, author, state, text, url, at_ms: at.as_millisecond() }
    }
}

impl From<Conversation> for Thread {
    fn from(thread: Conversation) -> Self {
        let Conversation { id, is_resolved, path: file, line, comments } = thread;
        Self { id, is_resolved, file, line, comments: visible(comments) }
    }
}

//! What every code host has to do.

use std::time::Duration;

use huxflux_github::Github;
use huxflux_hostkit::{Place, code_host_suite};
use huxflux_pulls::{CheckState, CodeHost, Comment, Details, Mergeable, PullState, Reason, ReviewState};
use huxflux_store::Clock;
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::support::{
    pair,
    pull::{Pull, check, requested, said, with},
    server::{Fault, Server},
};

struct Fake {
    server: Server,
    github: Github,
    clock: Clock,
}

async fn place() -> Fake {
    let (server, github, clock) = pair().await;
    Fake { server, github, clock }
}

code_host_suite!(place);

impl Place for Fake {
    fn host(&self) -> &dyn CodeHost {
        &self.github
    }

    fn add(&self, repository: &str, parent: Option<&str>) {
        match parent {
            Some(parent) => self.server.fork(repository, parent),
            None => self.server.add_repository(repository),
        }
    }

    fn rename(&self, from: &str, to: &str) {
        self.server.rename(from, to);
    }

    fn put(&self, repository: &str, pull: Details) {
        // Only checks that a repository requires stand in the way.
        let is_about_checks =
            |reason: &Reason| matches!(reason, Reason::ChecksFailing | Reason::ChecksPending);
        let is_required = pull.merge.reasons.iter().any(is_about_checks);
        let names = pull.checks.iter().filter(|_| is_required).map(|check| &*check.name.clone().leak());
        self.server.set(repository, |settings| settings.checks = names.collect());
        self.server.put(repository, translated(repository, pull));
    }

    fn make_administrator(&self, repository: &str) {
        self.server.set(repository, |settings| {
            (settings.permission, settings.is_admin) = ("ADMIN", true);
        });
    }

    fn merges(&self) -> usize {
        self.server.merged().len()
    }

    fn asked_reviewers(&self) -> Vec<String> {
        self.server.asked_reviewers()
    }

    fn fail(&self, after: usize, fault: huxflux_hostkit::Fault) {
        use huxflux_hostkit::Fault as Any;
        let fault = match fault {
            Any::Limited(None) => Fault::Status(429, &[], ""),
            Any::Limited(Some(90)) => Fault::Status(403, &[("retry-after", "90")], "Slow down."),
            Any::Limited(Some(_)) => panic!("only 90 seconds"),
            Any::SignedOut => Fault::Status(401, &[], "Bad credentials"),
            Any::NotAllowed => Fault::Status(403, &[], "Resource not accessible"),
            Any::Broken => Fault::Status(502, &[], "Bad gateway"),
            Any::Lost => Fault::Lost,
            Any::Page => Fault::Page,
        };
        let mut faults = vec![Fault::No; after];
        faults.push(fault);
        self.server.fail(&faults);
    }

    fn requests(&self) -> usize {
        self.server.requests().len()
    }

    fn now_ms(&self) -> i64 {
        self.clock.now().as_millisecond()
    }

    fn pass(&self, time: Duration) {
        self.clock.advance(time);
    }
}

fn at(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).unwrap()
}

fn comment(comment: &Comment) -> Value {
    let association = if comment.author.is_trusted { "MEMBER" } else { "NONE" };
    let said = said(&comment.id, &comment.author.name, association, at(comment.at_ms));
    with(said, &json!({ "body": comment.text }))
}

fn translated(repository: &str, pull: Details) -> Pull {
    let Details { summary, merge, checks, reviews, review_requests, threads, comments } = pull;
    let (merge_state, decision, checks_state) = match (merge.mergeable, merge.reasons.first()) {
        (Mergeable::Yes, _) => ("CLEAN", None, "SUCCESS"),
        (Mergeable::No, Some(Reason::Conflicts)) => ("DIRTY", None, "SUCCESS"),
        (Mergeable::No, Some(Reason::ReviewNeeded)) => ("BLOCKED", Some("REVIEW_REQUIRED"), "SUCCESS"),
        (Mergeable::No, Some(Reason::ChangesRequested)) => ("BLOCKED", Some("CHANGES_REQUESTED"), "SUCCESS"),
        (Mergeable::No, Some(Reason::ChecksFailing)) => ("BLOCKED", None, "FAILURE"),
        (Mergeable::No, Some(Reason::ChecksPending)) => ("BLOCKED", None, "PENDING"),
        (Mergeable::No, Some(Reason::Behind)) => ("BEHIND", None, "SUCCESS"),
        _ => ("UNKNOWN", None, "SUCCESS"),
    };
    let result = |state| match state {
        CheckState::Pending => "",
        CheckState::Passed => "SUCCESS",
        CheckState::Failed => "FAILURE",
        CheckState::Cancelled => "CANCELLED",
        CheckState::Skipped => "SKIPPED",
        CheckState::Unknown => "SOMETHING_NEW",
    };
    let reviews = reviews.iter().map(|review| {
        let state = match review.state {
            ReviewState::Approved => "APPROVED",
            ReviewState::ChangesRequested => "CHANGES_REQUESTED",
            _ => panic!("not in the suite"),
        };
        let association = if review.author.is_trusted { "MEMBER" } else { "NONE" };
        let said = said(&review.id, &review.author.name, association, at(review.at_ms));
        with(said, &json!({ "state": state, "submittedAt": at(review.at_ms) }))
    });
    let threads = threads.iter().map(|thread| {
        json!({
            "id": thread.id, "isResolved": thread.is_resolved, "path": thread.file, "line": thread.line,
            "comments": { "nodes": thread.comments.iter().map(comment).collect::<Vec<_>>() },
        })
    });
    let from = summary.from.filter(|from| from != repository);
    Pull {
        number: summary.number,
        line: summary.line,
        commit: summary.commit,
        from: from.map(|from| &*from.leak()),
        state: match summary.state {
            PullState::Merged => "MERGED",
            PullState::Closed => "CLOSED",
            PullState::Open | PullState::Draft => "OPEN",
        },
        is_draft: summary.state == PullState::Draft,
        created: at(summary.created_at_ms),
        updated: at(summary.updated_at_ms),
        merge_state,
        decision,
        checks_state,
        checks: checks.iter().map(|one| check(&one.name, result(one.state))).collect(),
        reviews: reviews.collect(),
        threads: threads.collect(),
        comments: comments.iter().map(comment).collect(),
        requested: review_requests.iter().filter_map(|one| one.name.as_deref()).map(requested).collect(),
        stacked: None,
    }
}

//! What GitHub is told to merge, and what an administrator must hear about before.

use huxflux_github::Github;
use huxflux_pulls::{
    Blocker, CheckState, CodeHost, HostErrorKind, MergeMethod, MergeOrder, MergeState, Merging, PullState,
    Reason,
};
use serde_json::{Value, json};

use crate::support::{
    merges::Settings,
    pair,
    pull::{Pull, check, open},
    server::{Fault, Server},
};

const APP: &str = "me/app";

/// A repository with these settings and one pull request.
async fn with(change: impl FnOnce(&mut Settings), pull: Pull) -> (Server, Github) {
    let (server, github, _) = pair().await;
    server.open(APP, pull);
    server.set(APP, change);
    (server, github)
}

fn ordinary() -> MergeOrder {
    MergeOrder {
        commit: "c1".into(),
        method: MergeMethod::Squash,
        title: None,
        text: None,
        joins_queue: false,
        skip_requirements: false,
    }
}

async fn state(github: &Github) -> MergeState {
    github.merge_state(APP, 1).await.result.unwrap()
}

async fn send(github: &Github, order: &MergeOrder) -> Result<Merging, HostErrorKind> {
    let mut result = github.merge(APP, 1, order).await.result;
    while let Ok(Merging::Pending(ticket)) = &result {
        result = github.merging(APP, 1, ticket).await.result;
    }
    result.map_err(|error| error.kind)
}

/// Its reason, its name and whether it can be skipped.
fn short(blockers: &[Blocker]) -> Vec<(Reason, &str, bool)> {
    blockers.iter().map(|one| (one.reason, one.name.as_deref().unwrap_or(""), one.can_skip)).collect()
}

/// GitHub's older address to merge at would let this through.
#[tokio::test]
async fn an_administrator_skips_nothing_without_saying_so() {
    let pull = Pull { checks: vec![check("test", "FAILURE")], ..open(1, "a", "c1") };
    let rules = |settings: &mut Settings| {
        (settings.permission, settings.is_admin) = ("ADMIN", true);
        settings.checks = vec!["test"];
    };
    let (server, github) = with(rules, pull).await;
    let found = state(&github).await;
    assert!(found.may_skip);
    assert_eq!(short(&found.blockers), [(Reason::ChecksFailing, "CI / test", true)]);
    assert_eq!(send(&github, &ordinary()).await, Err(HostErrorKind::Conflict));
    assert_eq!(server.merged(), Vec::<String>::new());
    let past = MergeOrder { skip_requirements: true, ..ordinary() };
    assert_eq!(send(&github, &past).await, Ok(Merging::Merged));
    assert_eq!(server.merged(), ["1 squash past the rules"]);
}

#[tokio::test]
async fn everything_a_ruleset_wants_is_named() {
    let threads = vec![json!({ "id": "t", "isResolved": false, "comments": { "nodes": [] } })];
    let checks = vec![check("lint", ""), check("optional", "FAILURE")];
    let decision = Some("REVIEW_REQUIRED");
    let pull = Pull { decision, checks, threads, ..open(1, "a", "c1") };
    let rules = |settings: &mut Settings| {
        settings.is_admin = true;
        settings.rule_checks = vec!["lint", "never-started"];
        (settings.needs_threads, settings.needs_signatures, settings.is_strict) = (true, true, true);
    };
    let (_server, github) = with(rules, pull).await;
    let found = state(&github).await.blockers;
    let expected = [
        (Reason::ChecksPending, "CI / lint", true),
        (Reason::ChecksPending, "never-started", true),
        (Reason::ReviewNeeded, "", true),
        (Reason::ThreadsOpen, "", true),
        (Reason::Other, "required_signatures", true),
        (Reason::Behind, "", true),
    ];
    assert_eq!(short(&found), expected);
    assert_eq!(found[2].note.as_deref(), Some("It needs 2."));
}

#[tokio::test]
async fn what_cannot_be_named_cannot_be_skipped() {
    let rules = |settings: &mut Settings| (settings.is_admin, settings.has_secret_rule) = (true, true);
    let (_server, github) = with(rules, open(1, "a", "c1")).await;
    assert_eq!(short(&state(&github).await.blockers), [(Reason::Other, "", false)]);
}

#[tokio::test]
async fn some_things_nobody_can_go_past() {
    let admin = |settings: &mut Settings| settings.is_admin = true;
    for (pull, expected) in [
        (Pull { merge_state: "DIRTY", ..open(1, "a", "c1") }, (Reason::Conflicts, "")),
        (Pull { is_draft: true, ..open(1, "a", "c1") }, (Reason::Draft, "")),
        (Pull { merge_state: "UNKNOWN", ..open(1, "a", "c1") }, (Reason::Other, "not_ready")),
        (Pull { merge_state: "SOMETHING_NEW", ..open(1, "a", "c1") }, (Reason::Other, "not_ready")),
        (Pull { stacked: Some(2), ..open(1, "a", "c1") }, (Reason::Other, "stack")),
    ] {
        let (_server, github) = with(admin, pull).await;
        let found = state(&github).await.blockers;
        assert_eq!(short(&found), [(expected.0, expected.1, false)]);
    }
    let (_server, github) = with(|settings| settings.permission = "READ", open(1, "a", "c1")).await;
    assert_eq!(short(&state(&github).await.blockers), [(Reason::NotAllowed, "", false)]);
}

/// Past the first page of checks.
#[tokio::test]
async fn a_failed_check_is_found_among_very_many() {
    let mut checks: Vec<Value> = (0..230).map(|number| check(&format!("ok-{number}"), "SUCCESS")).collect();
    checks.push(check("last", "FAILURE"));
    let rules = |settings: &mut Settings| (settings.is_admin, settings.checks) = (true, vec!["last"]);
    let (_server, github) = with(rules, Pull { checks, ..open(1, "a", "c1") }).await;
    assert_eq!(short(&state(&github).await.blockers), [(Reason::ChecksFailing, "CI / last", true)]);
    let details = github.details(APP, &[1]).await.result.unwrap().remove(0);
    assert_eq!((details.checks.len(), details.checks[230].state), (231, CheckState::Failed));
}

#[tokio::test]
async fn a_merge_queue_is_joined_and_only_left_out_on_purpose() {
    let rules = |settings: &mut Settings| (settings.is_admin, settings.has_queue) = (true, true);
    let (server, github) = with(rules, open(1, "a", "c1")).await;
    assert_eq!(short(&state(&github).await.blockers), [(Reason::MergeQueue, "", true)]);
    assert_eq!(send(&github, &ordinary()).await, Err(HostErrorKind::Conflict));
    let queued = MergeOrder { joins_queue: true, ..ordinary() };
    assert_eq!(send(&github, &queued).await, Ok(Merging::Queued));
    assert!(state(&github).await.is_queued);
    assert_eq!(server.merged(), Vec::<String>::new());

    let (server, github) = with(rules, open(1, "a", "c1")).await;
    let past = MergeOrder { skip_requirements: true, ..ordinary() };
    assert_eq!(send(&github, &past).await, Ok(Merging::Merged));
    assert_eq!(server.merged(), ["1 squash past the rules"]);
}

/// Someone pushes between the question and the merge itself.
#[tokio::test]
async fn a_commit_that_comes_meanwhile_is_not_merged() {
    let (server, github) = with(|_| {}, open(1, "a", "c1")).await;
    server.known().merges.pushed = Some("c2".into());
    assert_eq!(send(&github, &ordinary()).await, Err(HostErrorKind::Outdated));
    assert_eq!(server.merged(), Vec::<String>::new());
}

#[tokio::test]
async fn a_slow_merge_is_asked_about_until_it_is_done() {
    let (server, github) = with(|_| {}, open(1, "a", "c1")).await;
    server.known().merges.rounds = 3;
    let first = github.merge(APP, 1, &ordinary()).await.result;
    assert_eq!(first, Ok(Merging::Pending("0".into())));
    // Someone else, or a request whose answer was lost.
    let same = github.merge(APP, 1, &ordinary()).await.result;
    assert_eq!(same, Ok(Merging::Pending("0".into())));
    let other = MergeOrder { method: MergeMethod::Rebase, ..ordinary() };
    assert_eq!(send(&github, &other).await, Err(HostErrorKind::Conflict));
    assert_eq!(send(&github, &ordinary()).await, Ok(Merging::Merged));
    assert_eq!(server.merged(), ["1 squash"]);
}

/// The older address would work there, and is the one that skips.
#[tokio::test]
async fn an_old_github_is_not_merged_on_at_all() {
    let old = |settings: &mut Settings| (settings.is_admin, settings.is_old) = (true, true);
    let (server, github) = with(old, open(1, "a", "c1")).await;
    server.requests();
    assert_eq!(send(&github, &ordinary()).await, Err(HostErrorKind::Unsupported));
    assert_eq!((server.requests().len(), server.merged().len()), (1, 0));
}

#[tokio::test]
async fn a_refusal_keeps_its_kind() {
    let (server, github) = with(|_| {}, open(1, "a", "c1")).await;
    for (status, kind) in [
        (401, HostErrorKind::NotSignedIn),
        (403, HostErrorKind::NotAllowed),
        (502, HostErrorKind::Unavailable),
    ] {
        server.fail(&[Fault::Status(status, &[], "no")]);
        assert_eq!(send(&github, &ordinary()).await, Err(kind), "{status}");
    }
    let asked = github.ask_reviewers(APP, 1, &["stranger".into()]).await.result.unwrap_err();
    assert_eq!(asked.kind, HostErrorKind::Conflict);
    assert!(asked.message.contains("collaborators"), "{}", asked.message);
}

#[tokio::test]
async fn a_part_that_only_administrators_see_can_be_missing_but_no_other() {
    let (server, github) = with(|_| {}, open(1, "a", "c1")).await;
    let hidden = |field: &str| {
        let path = ["repository", "pullRequest", "baseRef", field];
        json!({ "type": "FORBIDDEN", "message": "Resource not accessible", "path": path })
    };
    server.add_error(hidden("branchProtectionRule"));
    assert_eq!(state(&github).await.blockers, []);
    server.add_error(hidden("rules"));
    let error = github.merge_state(APP, 1).await.result.unwrap_err();
    assert_eq!(error.kind, HostErrorKind::NotAllowed, "{}", error.message);
}

#[tokio::test]
async fn the_ways_are_those_that_every_setting_allows() {
    let (server, github) = with(|_| {}, open(1, "a", "c1")).await;
    let found = state(&github).await;
    assert_eq!(found.methods, [MergeMethod::Merge, MergeMethod::Squash, MergeMethod::Rebase]);
    assert_eq!(found.usual, Some(MergeMethod::Squash));
    server.set(APP, |settings| settings.methods = vec!["REBASE"]);
    assert_eq!(state(&github).await.methods, [MergeMethod::Rebase]);
}

/// The hub asks for the line where the work comes from, which can be a fork.
#[tokio::test]
async fn a_line_of_a_fork_is_deleted_there() {
    let (server, github) = with(|_| {}, open(1, "a", "c1")).await;
    server.fork("you/app", APP);
    server.open(APP, Pull { from: Some("you/app"), ..open(2, "b", "c2") });
    github.delete_line("you/app", "b", "c2").await.result.unwrap();
    let kept = github.delete_line(APP, "a", "c0").await.result.unwrap_err();
    assert_eq!(kept.kind, HostErrorKind::Outdated);
    assert_eq!(state(&github).await.summary.state, PullState::Open);
}

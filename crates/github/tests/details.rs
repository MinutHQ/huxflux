//! Checks, reviews and comments.

use huxflux_pulls::{CheckState, CodeHost, HostErrorKind, Mergeable, Reason, ReviewState};
use serde_json::{Value, json};

use crate::support::{
    pair,
    pull::{Pull, check, open, requested, said, with},
};

#[tokio::test]
async fn checks_belong_to_the_commit_and_new_words_are_shown() {
    use CheckState::{Cancelled, Failed, Passed, Pending, Skipped, Unknown};
    let (server, github, _) = pair().await;
    let old = json!({ "__typename": "StatusContext", "context": "old", "state": "ERROR", "targetUrl": null });
    let new = json!({ "__typename": "Something" });
    let mut checks: Vec<_> =
        ["", "SUCCESS", "FAILURE", "TIMED_OUT", "CANCELLED", "SKIPPED", "NEUTRAL", "ACTION_REQUIRED"]
            .iter()
            .map(|result| check("test", result))
            .collect();
    checks.extend([old, new]);
    server.open("me/app", Pull { checks, ..open(1, "a", "c1") });
    let details = github.details("me/app", &[1]).await.result.unwrap();
    let found: Vec<_> = details[0].checks.iter().map(|check| check.state).collect();
    let expected = [Pending, Passed, Failed, Failed, Cancelled, Skipped, Skipped, Unknown, Failed, Unknown];
    assert_eq!(found, expected);
    let checks = &details[0].checks;
    assert!(checks.iter().all(|check| check.commit == "c1"));
    assert_eq!((checks[0].name.as_str(), checks[8].name.as_str()), ("CI / test", "old"));
    assert_eq!(checks[7].note.as_deref(), Some("ACTION_REQUIRED"));
}

#[tokio::test]
async fn a_team_that_is_asked_for_a_review_has_no_name() {
    let (server, github, _) = pair().await;
    let bot = json!({ "requestedReviewer": { "__typename": "Bot", "login": "helper" } });
    let team = json!({ "requestedReviewer": { "__typename": "Team" } });
    let hidden = json!({ "requestedReviewer": null });
    let asked = vec![requested("me"), bot, team, hidden];
    server.open("me/app", Pull { requested: asked, ..open(1, "a", "c1") });
    let details = github.details("me/app", &[1]).await.result.unwrap();
    let requests = details[0].review_requests.iter();
    let found: Vec<_> = requests.map(|one| (one.name.as_deref(), one.is_own, one.is_team)).collect();
    let expected =
        [(Some("me"), true, false), (Some("helper"), false, false), (None, false, true), (None, false, true)];
    assert_eq!(found, expected);
}

#[tokio::test]
async fn it_says_who_has_a_say() {
    let (server, github, clock) = pair().await;
    let comments = [("me", "OWNER"), ("ann", "MEMBER"), ("bo", "CONTRIBUTOR"), ("app", "NONE")]
        .map(|(by, association)| said(by, by, association, clock.now()));
    let hidden = with(said("spam", "ann", "MEMBER", clock.now()), &json!({ "isMinimized": true }));
    let gone = with(said("gone", "x", "NONE", clock.now()), &json!({ "author": null }));
    let comments = comments.into_iter().chain([hidden, gone]).collect();
    server.open("me/app", Pull { comments, ..open(1, "a", "1") });
    let details = github.details("me/app", &[1]).await.result.unwrap();
    let authors = details[0].comments.iter().map(|one| {
        let author = &one.author;
        (author.name.as_str(), author.is_own, author.is_trusted)
    });
    let expected = [
        ("me", true, true),
        ("ann", false, true),
        ("bo", false, false),
        ("app", false, true),
        ("ghost", false, false),
    ];
    assert_eq!(authors.collect::<Vec<_>>(), expected);
}

#[tokio::test]
async fn reviews_and_threads_are_read_but_not_unfinished_ones() {
    let (server, github, clock) = pair().await;
    let review = |id: &str, state: &str, at: Option<jiff::Timestamp>| {
        with(said(id, "ann", "MEMBER", clock.now()), &json!({ "state": state, "submittedAt": at }))
    };
    let now = Some(clock.now());
    let reviews = vec![
        review("r1", "CHANGES_REQUESTED", now),
        review("r2", "APPROVED", now),
        review("r3", "PENDING", None),
    ];
    let threads = vec![json!({
        "id": "t1", "isResolved": true, "path": "src/a.rs", "line": 7,
        "comments": { "nodes": [said("c1", "ann", "MEMBER", clock.now()), null] },
    })];
    server.open("me/app", Pull { reviews, threads, ..open(1, "a", "1") });
    let details = github.details("me/app", &[1]).await.result.unwrap();
    let states: Vec<_> = details[0].reviews.iter().map(|review| review.state).collect();
    assert_eq!(states, [ReviewState::ChangesRequested, ReviewState::Approved]);
    let thread = &details[0].threads[0];
    assert_eq!((thread.file.as_deref(), thread.line, thread.is_resolved), (Some("src/a.rs"), Some(7), true));
    assert_eq!(thread.comments[0].text, "about c1");
}

#[tokio::test]
async fn why_it_cannot_be_merged_is_never_guessed() {
    let (server, github, _) = pair().await;
    let blocked = |number, decision, checks_state| {
        let checks = vec![check("test", "SUCCESS")];
        Pull { merge_state: "BLOCKED", decision, checks_state, checks, ..open(number, "a", "1") }
    };
    server.open("me/app", open(1, "a", "1"));
    server.open("me/app", Pull { merge_state: "DIRTY", ..open(2, "a", "1") });
    server.open("me/app", blocked(3, Some("REVIEW_REQUIRED"), "PENDING"));
    server.open("me/app", blocked(4, Some("CHANGES_REQUESTED"), "FAILURE"));
    server.open("me/app", blocked(5, Some("APPROVED"), "SUCCESS"));
    server.open("me/app", Pull { merge_state: "SOMETHING_NEW", ..open(6, "a", "1") });
    let mut details = github.details("me/app", &[1, 2, 3, 4, 5, 6]).await.result.unwrap();
    details.sort_by_key(|details| details.summary.number);
    let lines = details[1].summary.lines.map(|lines| (lines.added, lines.removed));
    assert_eq!(lines, Some((12, 2)));
    let merges: Vec<_> =
        details.into_iter().map(|one| (one.merge.mergeable, one.merge.reasons, one.merge.note)).collect();
    let no = |reasons: &[Reason], note: Option<&str>| (Mergeable::No, reasons.to_vec(), note.map(Into::into));
    let expected = [
        (Mergeable::Yes, vec![], None),
        no(&[Reason::Conflicts], None),
        no(&[Reason::ReviewNeeded, Reason::ChecksPending], None),
        no(&[Reason::ChangesRequested, Reason::ChecksFailing], None),
        no(&[Reason::Other], Some("BLOCKED")),
        (Mergeable::Unknown, vec![], Some("SOMETHING_NEW".into())),
    ];
    assert_eq!(merges, expected);
}

#[tokio::test]
async fn several_are_read_in_one_request_and_missing_ones_are_left_out() {
    let (server, github, _) = pair().await;
    (1..=20).for_each(|number| server.open("me/app", open(number, "a", "1")));
    let mut numbers: Vec<u64> = (1..=19).collect();
    numbers.push(99);
    let answer = github.details("me/app", &numbers).await;
    assert_eq!(answer.used.unwrap().cost, 7);
    assert_eq!(answer.result.unwrap().len(), 19);
    assert_eq!(server.requests(), ["graphql"]);
}

#[tokio::test]
async fn what_may_not_be_read_does_not_look_missing() {
    let (server, github, _) = pair().await;
    server.open("me/app", open(1, "a", "1"));
    let forbidden = |path: Value| json!({ "type": "FORBIDDEN", "message": "No access.", "path": path });
    let rollup = json!(["repository", "p1", "commits", "nodes", 0, "commit", "statusCheckRollup"]);
    server.add_error(forbidden(rollup));
    let details = github.details("me/app", &[1]).await.result.unwrap();
    let check = &details[0].checks[0];
    assert_eq!((check.state, check.note.as_deref()), (CheckState::Unknown, Some("No access.")));

    server.add_error(forbidden(json!(["repository", "p1"])));
    assert_eq!(github.details("me/app", &[1]).await.result.unwrap_err().kind, HostErrorKind::NotAllowed);
    assert_eq!(github.details("me/none", &[1]).await.result.unwrap_err().kind, HostErrorKind::NotFound);
}

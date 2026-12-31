//! What no other code host does.

use huxflux_hostkit::{Place, author, check, comment, pull, review};
use huxflux_pulls::{CheckState, CodeHost, Details, HostErrorKind, Mergeable, NewPull, Reason, ReviewState};
use serde_json::{Value, json};

use super::{Asked, place, server::Server};

const APP: &str = "me/app";

/// A GitLab with one merge request.
async fn with(change: impl FnOnce(&mut Details)) -> Asked {
    let place = place().await;
    place.server.add(APP, None);
    let mut one = pull(APP, 1, "a", "c1", place.now_ms());
    change(&mut one);
    place.server.put(APP, one);
    place
}

async fn read(place: &Asked) -> Details {
    place.host.details(APP, &[1]).await.result.unwrap().pop().unwrap()
}

/// The free plan allows 100 requests in a minute.
#[tokio::test]
async fn it_asks_no_more_than_it_needs() {
    let place = with(|one| one.checks = vec![check("test", "c1", CheckState::Passed)]).await;
    place.server.limit(100);
    let answer = place.host.details(APP, &[1]).await;
    let used = answer.used.unwrap();
    assert_eq!((place.requests(), used.cost, used.size, used.remaining), (3, 3, 100, 98));
    assert_eq!(used.resets_at_ms, place.now_ms() + 60_000);

    place.server.update(APP, 1, |one| {
        one.reviews = vec![review("ann", ReviewState::ChangesRequested, 0)];
        one.comments = vec![comment("c", author("bo", false), 0)];
    });
    let answer = place.host.details(APP, &[1]).await;
    assert_eq!((place.requests(), answer.used.unwrap().cost), (7, 7));
    place.host.details(APP, &[1]).await.result.unwrap();
    assert_eq!(place.requests(), 6, "it knows by now who it is");
    assert_eq!(place.host.details_at_once(), 4);
}

/// The state has no time, and the hub tells an agent once about each ID.
#[tokio::test]
async fn asking_for_changes_again_is_a_new_review() {
    let place = with(|one| one.reviews = vec![review("ann", ReviewState::ChangesRequested, 60_000)]).await;
    let first = read(&place).await.reviews.remove(0);
    assert_eq!((first.at_ms, first.author.is_trusted), (60_000, true));
    let ask_again = |one: &mut Details| one.reviews[0].at_ms = 120_000;
    place.server.update(APP, 1, ask_again);
    let second = read(&place).await.reviews.remove(0);
    assert!(second.at_ms == 120_000 && second.id != first.id);
    place.server.update(APP, 1, |one| one.reviews[0].state = ReviewState::Dismissed);
    assert_eq!(read(&place).await.reviews[0].state, ReviewState::Dismissed);
}

#[tokio::test]
async fn a_failure_that_is_allowed_is_not_one() {
    let place = with(|one| one.checks = vec![check("test", "c1", CheckState::Passed)]).await;
    let status = |name: &str, status: &str, may_fail: bool| json!({ "name": name, "status": status, "allow_failure": may_fail, "target_url": "javascript:a" });
    let all = json!([status("a", "failed", true), status("b", "manual", false), status("c", "new", false)]);
    place.server.differs("repository/commits/c1/statuses", all);
    let checks = read(&place).await.checks;
    let found: Vec<_> = checks.iter().map(|one| (one.state, one.note.as_deref())).collect();
    let expected = [
        (CheckState::Skipped, Some("failed, which is allowed")),
        (CheckState::Skipped, None),
        (CheckState::Unknown, Some("new")),
    ];
    assert_eq!(found, expected);
    assert!(checks.iter().all(|one| one.url.is_none()), "anyone who may report a status chooses its link");
}

/// It can run for the result of the merge, which has a commit that nobody pushed.
#[tokio::test]
async fn a_pipeline_counts_only_for_the_newest_commit() {
    let place = with(|one| one.checks = vec![check("test", "c1", CheckState::Passed)]).await;
    let pipeline = json!({ "id": 5, "sha": "merged", "project_id": 10, "status": "failed", "web_url": "x" });
    place.server.differs("merge_requests/1", json!({ "head_pipeline": pipeline }));
    let jobs = json!([{ "name": "test", "status": "failed", "allow_failure": false, "target_url": null }]);
    place.server.differs("repository/commits/merged/statuses", jobs);
    for (parent, expected) in [("c1", Some(("c1", CheckState::Failed))), ("c0", None)] {
        place.server.differs("repository/commits/merged", json!({ "parent_ids": ["main", parent] }));
        let checks = read(&place).await.checks;
        let found = checks.first().map(|one| (one.commit.as_str(), one.state));
        assert_eq!(found, expected, "{parent}");
    }
}

#[tokio::test]
async fn why_it_cannot_be_merged_is_never_guessed() {
    let place = with(|_| {}).await;
    let words = |status: &str| json!({ "detailed_merge_status": status });
    for (status, mergeable, reasons, note) in [
        ("need_rebase", Mergeable::No, vec![Reason::Behind], None),
        ("discussions_not_resolved", Mergeable::No, vec![Reason::ThreadsOpen], None),
        ("ci_still_running", Mergeable::No, vec![Reason::ChecksPending], None),
        ("draft_status", Mergeable::No, vec![Reason::Draft], None),
        ("merge_time", Mergeable::No, vec![Reason::Other], Some("merge_time")),
        ("something_new", Mergeable::Unknown, vec![], Some("something_new")),
        ("constructor", Mergeable::Unknown, vec![], Some("constructor")),
    ] {
        place.server.differs("merge_requests/1", words(status));
        let merge = read(&place).await.merge;
        assert_eq!((merge.mergeable, merge.reasons, merge.note.as_deref()), (mergeable, reasons, note));
    }
}

#[tokio::test]
async fn of_very_many_comments_the_newest_are_read() {
    let say = |number: i64| comment(&number.to_string(), author("ann", true), number);
    let place = with(|one| one.comments = (1..=1150).map(say).collect()).await;
    let comments = read(&place).await.comments;
    let times: Vec<_> = comments.iter().map(|one| one.at_ms).collect();
    assert_eq!(times, (1..=100).chain(301..=1150).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_fork_can_be_a_project_of_its_own() {
    let place = place().await;
    place.server.add("them/app", None);
    place.server.add("me/copy", Some("them/app"));
    place.server.differs("", json!({ "mr_default_target_self": true }));
    assert_eq!(place.host.repository("me/copy").await.result.unwrap().parent, None);
}

#[tokio::test]
async fn the_token_goes_nowhere_else() {
    let place = with(|_| {}).await;
    let other = Server::start(place.server.clock.clone()).await;
    let outside = place.server.address.replace("/git", "/other");
    for to in [format!("{}/api/v4/user", other.address), format!("{outside}/api/v4/user")] {
        place.server.say_next((302, vec![("location", to)], Value::Null));
        let error = place.host.repository(APP).await.result.unwrap_err();
        assert_eq!(error.kind, HostErrorKind::Unavailable);
        assert!(error.message.contains("may not get the token"), "{}", error.message);
    }
    assert_eq!((other.requests().len(), place.requests()), (0, 2));
}

#[tokio::test]
async fn a_token_that_may_only_read_says_what_it_needs() {
    let place = with(|_| {}).await;
    let more = "The request requires higher privileges than provided by the access token.";
    let body = json!({ "error": "insufficient_scope", "error_description": more, "scope": "api" });
    place.server.say_next((403, Vec::new(), body));
    let error = place.host.repository(APP).await.result.unwrap_err();
    assert_eq!(error.kind, HostErrorKind::NotAllowed);
    assert!(error.message.contains(more) && error.message.ends_with("it needs the scope api."));
}

#[tokio::test]
async fn one_that_is_open_is_found_without_the_right_to_open() {
    let place = with(|_| {}).await;
    let (base, title) = ("main".into(), "Add it".into());
    let new = NewPull { from: APP.into(), line: "a".into(), base, title, text: String::new(), draft: false };
    assert_eq!(place.host.open(APP, &new).await.result.unwrap().number, 1);
    assert_eq!(place.requests(), 2, "for the project and the merge request");
}

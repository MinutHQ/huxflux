//! Against a server that plays Linear. Its form is that of the official JavaScript package, version 104.3.0.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a failed test should stop here"
)]

mod support;

use huxflux_kernel::Used;
use huxflux_trackerkit::{Fault, issue_tracker_suite};
use huxflux_trackers::{Target, TrackerErrorKind};
use serde_json::json;
use support::{place, say};

issue_tracker_suite!(place);

#[tokio::test]
async fn it_says_how_much_of_the_limit_is_left() {
    let place = place().await;
    let answer = place.tracker.person(&place.access).await;
    let used = Used { cost: 1, size: 2500, remaining: 2400, resets_at_ms: 1_767_229_200_000 };
    assert_eq!(answer.used, Some(used));
}

/// They come with any status, even a success.
#[tokio::test]
async fn errors_in_the_body_count_more_than_the_status() {
    let place = place().await;
    let until_ms = Some(1_767_229_200_000);
    for (kind, status, remaining, expected) in [
        ("ratelimited", 400, 0, TrackerErrorKind::RateLimited { until_ms }),
        // The other limit, which has no time that could be trusted.
        ("ratelimited", 400, 7, TrackerErrorKind::RateLimited { until_ms: None }),
        ("authentication error", 400, 7, TrackerErrorKind::NotSignedIn),
        ("forbidden", 200, 7, TrackerErrorKind::NotAllowed),
        ("invalid input", 200, 7, TrackerErrorKind::Refused),
        ("internal error", 200, 7, TrackerErrorKind::Unavailable),
        ("something new", 200, 7, TrackerErrorKind::Unavailable),
    ] {
        say(
            &place,
            status,
            remaining,
            json!({ "data": null, "errors": [
            { "message": "x", "extensions": { "type": kind, "userPresentableMessage": "Nicer" } },
        ] }),
        );
        let error = place.tracker.comments(&place.access, "id-1").await.result.unwrap_err();
        assert_eq!((error.kind, error.message.as_str()), (expected, "Linear says: Nicer"), "{kind}");
    }
}

#[tokio::test]
async fn what_is_ready_comes_before_ideas() {
    let place = place().await;
    let to = Target { progress: huxflux_tasks::Progress::Open, name: None };
    let state = place.tracker.move_issue(&place.access, "id-1", &to).await.result.unwrap();
    assert_eq!(state.name, "Todo");
}

#[tokio::test]
async fn a_new_comment_gives_another_version() {
    let place = place().await;
    let version = async || {
        let read = place.tracker.issues(&place.access, &["id-1".into()]).await.result.unwrap();
        read.found.into_iter().next().unwrap().version
    };
    let before = version().await;
    place
        .tracker
        .comment(&place.access, "id-1", "0199a1b2-c3d4-4e5f-8a6b-7c8d9e0f1a2b", "x")
        .await
        .result
        .unwrap();
    assert_ne!(version().await, before);
}

#[tokio::test]
async fn a_repeated_comment_is_refused() {
    let place = place().await;
    let once = "0199a1b2-c3d4-4e5f-8a6b-7c8d9e0f1a2b";
    let send = async || place.tracker.comment(&place.access, "id-1", once, "x").await.result;
    place.service.fail(Fault::Lost);
    assert_eq!(send().await.unwrap_err().kind, TrackerErrorKind::Unavailable);
    assert_eq!(send().await.unwrap_err().kind, TrackerErrorKind::Refused);
    assert_eq!(place.board.board().comments.len(), 1);
}

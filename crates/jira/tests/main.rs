//! Against a server that plays Jira Cloud. Its form is that of the JavaScript package `jira.js`, version 6.6.0.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a failed test should stop here"
)]

mod support;

use huxflux_trackerkit::{Fault, issue_tracker_suite};
use huxflux_trackers::{Filter, TrackerErrorKind};
use serde_json::json;
use support::place;

issue_tracker_suite!(place);

#[tokio::test]
async fn addresses_of_a_board_count_too() {
    let place = place().await;
    let recognise = |path: &str| {
        let address = place.access.address.as_ref().unwrap().join(path).unwrap();
        place.tracker.recognise(&place.access, &address)
    };
    assert_eq!(recognise("browse/WEB-7?focusedId=1").as_deref(), Some("WEB-7"));
    assert_eq!(
        recognise("jira/software/projects/WEB/boards/1?selectedIssue=WEB-8").as_deref(),
        Some("WEB-8")
    );
    assert_eq!(recognise("jira/software/projects/WEB/boards/1"), None);
}

#[tokio::test]
async fn an_issue_that_could_not_be_read_is_not_missing() {
    let place = place().await;
    let body = json!({ "issues": [], "issueErrors": [{ "id": "id-1", "errorMessage": "Try again" }] });
    place.service.fail(Fault::Answer((200, Vec::new(), body)));
    let read = place.tracker.issues(&place.access, &["id-1".into()]).await.result.unwrap();
    assert_eq!((read.found.len(), read.failed), (0, vec!["id-1".to_owned()]));
}

#[tokio::test]
async fn a_refusal_says_why() {
    let place = place().await;
    let body = json!({ "errorMessages": ["No project \"X\"."], "errors": { "jql": "Look again." } });
    place.service.fail(Fault::Answer((400, Vec::new(), body)));
    let filter = Filter { project: Some("X".into()), ..Filter::default() };
    let error = place.tracker.matching(&place.access, &[filter], None, None).await.result.unwrap_err();
    assert_eq!(error.kind, TrackerErrorKind::Refused);
    assert!(error.message.ends_with("It says: No project \"X\". Look again."), "{}", error.message);
}

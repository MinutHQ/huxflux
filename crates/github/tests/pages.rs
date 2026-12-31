//! Long conversations. Every comment and every check is read, not only the newest.

use huxflux_pulls::CodeHost;
use serde_json::json;

use crate::support::{
    pair,
    pull::{Pull, check, open, said, with},
};

#[tokio::test]
async fn nothing_is_left_out_of_a_long_conversation() {
    let (server, github, clock) = pair().await;
    let say = |id: String| said(&id, "ann", "MEMBER", clock.now());
    let comments = (0..180).map(|number| say(format!("c{number}"))).collect();
    let review =
        |number| with(say(format!("r{number}")), &json!({ "state": "APPROVED", "submittedAt": clock.now() }));
    let thread = |number: usize| {
        let length = if number == 3 { 90 } else { 1 };
        let comments: Vec<_> = (0..length).map(|one| say(format!("t{number}-{one}"))).collect();
        json!({ "id": format!("t{number}"), "isResolved": false, "path": "a.rs", "line": number, "comments": { "nodes": comments } })
    };
    let checks = (0..120).map(|number| check(&number.to_string(), "SUCCESS")).collect();
    let long = Pull {
        comments,
        reviews: (0..70).map(review).collect(),
        threads: (0..100).map(thread).collect(),
        checks,
        ..open(1, "a", "c1")
    };
    server.open("me/app", long);
    server.open("me/app", open(2, "b", "c1"));
    let mut found = github.details("me/app", &[1, 2]).await.result.unwrap();
    found.sort_by_key(|one| one.summary.number);
    let one = &found[0];
    let ids: Vec<_> = one.comments.iter().map(|comment| comment.id.clone()).collect();
    assert_eq!(ids, (0..180).map(|number| format!("c{number}")).collect::<Vec<_>>());
    assert_eq!((one.reviews.len(), one.threads.len(), one.checks.len()), (70, 100, 120));
    assert_eq!((one.reviews[0].id.as_str(), one.threads[0].id.as_str()), ("r0", "t0"));
    let lengths: Vec<_> = one.threads.iter().map(|thread| thread.comments.len()).collect();
    assert_eq!((lengths[3], lengths.iter().sum::<usize>()), (90, 189));
    assert_eq!(one.threads[3].comments[0].id, "t3-0");
}

/// A short one costs one request, as before.
#[tokio::test]
async fn a_short_conversation_is_one_request() {
    let (server, github, _) = pair().await;
    server.open("me/app", open(1, "a", "c1"));
    server.requests();
    github.details("me/app", &[1]).await.result.unwrap();
    assert_eq!(server.requests().len(), 1);
}

//! Which pull requests changed, and what it costs to know.

use std::time::Duration;

use huxflux_pulls::{CodeHost, HostErrorKind, PullState};

use crate::support::{
    pair,
    pull::{Pull, open},
};

const SECOND: Duration = Duration::from_secs(1);

#[tokio::test]
async fn an_unchanged_repository_is_free() {
    let (server, github, clock) = pair().await;
    server.open("Me/App", open(1, "a", "1"));
    let first = github.changes("me/app", None).await;
    assert_eq!(first.used.unwrap().cost, 1);
    let first = first.result.unwrap();
    assert_eq!(first.pulls.len(), 1);
    clock.advance(60 * SECOND);
    let again = github.changes("me/app", Some(&first.cursor)).await;
    let used = again.used.unwrap();
    assert_eq!((used.cost, used.remaining, used.size), (0, 4999, 5000));
    let again = again.result.unwrap();
    assert!(again.pulls.is_empty() && again.is_complete && again.cursor == first.cursor);
}

#[tokio::test]
async fn only_what_changed_is_returned() {
    let (server, github, clock) = pair().await;
    for number in 1..=3 {
        server.open("me/app", open(number, "a", "1"));
        clock.advance(SECOND);
    }
    let first = github.changes("me/app", None).await.result.unwrap();
    server.update("me/app", 1, |pull| pull.commit = "2".into());
    let next = github.changes("me/app", Some(&first.cursor)).await.result.unwrap();
    let numbers: Vec<_> = next.pulls.iter().map(|pull| pull.number).collect();
    assert_eq!(numbers, [1, 3], "with the newest from before, in case it changed twice in one second");
    server.update("me/app", 1, |pull| pull.commit = "3".into());
    let next = github.changes("me/app", Some(&next.cursor)).await.result.unwrap();
    assert_eq!(next.pulls[0].commit, "3");
}

#[tokio::test]
async fn many_changes_take_more_pages_up_to_a_limit() {
    let (server, github, clock) = pair().await;
    let first = |number| open(number, "a", "1");
    server.open("me/app", first(1));
    let start = github.changes("me/app", None).await.result.unwrap();
    clock.advance(SECOND);
    (2..=120).for_each(|number| server.open("me/app", first(number)));
    let next = github.changes("me/app", Some(&start.cursor)).await;
    assert_eq!(next.used.unwrap().cost, 3);
    let next = next.result.unwrap();
    assert_eq!((next.pulls.len(), next.is_complete), (120, true));

    clock.advance(SECOND);
    (121..=400).for_each(|number| server.open("me/app", first(number)));
    let next = github.changes("me/app", Some(&next.cursor)).await.result.unwrap();
    assert_eq!((next.pulls.len(), next.is_complete), (200, false));
}

#[tokio::test]
async fn a_pull_request_is_translated() {
    let (server, github, _) = pair().await;
    let states = [("OPEN", false), ("OPEN", true), ("MERGED", false), ("CLOSED", false)];
    for (number, (state, is_draft)) in (1..).zip(states) {
        server.open("Me/App", Pull { state, is_draft, from: Some("You/App"), ..open(number, "a", "1") });
    }
    let mut pulls = github.changes("me/app", None).await.result.unwrap().pulls;
    pulls.sort_by_key(|pull| pull.number);
    let states: Vec<_> = pulls.iter().map(|pull| pull.state).collect();
    assert_eq!(states, [PullState::Open, PullState::Draft, PullState::Merged, PullState::Closed]);
    let read = github.details("me/app", &[1, 2, 3, 4]).await.result.unwrap();
    let mut read: Vec<_> = read.into_iter().map(|details| details.summary).collect();
    read.sort_by_key(|pull| pull.number);
    assert_eq!(read, pulls, "both ways of reading agree");
    assert_eq!((pulls[0].from.as_deref(), pulls[0].base.as_str()), (Some("you/app"), "main"));
    assert!(pulls[0].closed_at_ms.is_none() && pulls[2].closed_at_ms.is_some());
}

#[tokio::test]
async fn a_repository_tells_its_new_name_and_its_parent() {
    let (server, github, _) = pair().await;
    server.fork("Me/Old", "Them/App");
    server.rename("Me/Old", "Me/New");
    let found = github.repository("me/old").await.result.unwrap();
    assert_eq!((found.name.as_str(), found.parent), ("me/new", None));
    server.fork("me/fork", "Them/App");
    let found = github.repository("me/fork").await.result.unwrap();
    assert_eq!(found.parent.as_deref(), Some("them/app"));
    assert_eq!(github.repository("me/none").await.result.unwrap_err().kind, HostErrorKind::NotFound);
}

#[tokio::test]
async fn a_cursor_from_something_else_starts_again() {
    let (server, github, _) = pair().await;
    server.open("me/app", open(1, "a", "1"));
    assert_eq!(github.changes("me/app", Some("?")).await.result.unwrap().pulls.len(), 1);
}

//! What goes wrong, and how long to wait.

use huxflux_pulls::{CodeHost, HostErrorKind};

use crate::support::{pair, pull::open, server::Fault};

#[tokio::test]
async fn it_waits_as_long_as_it_is_told() {
    let (server, github, clock) = pair().await;
    server.open("me/app", open(1, "a", "1"));
    server.fail(&[
        Fault::Status(403, &[("retry-after", "90")], "You have exceeded a secondary rate limit."),
        Fault::Status(429, &[], ""),
    ]);
    let kind = github.changes("me/app", None).await.result.unwrap_err().kind;
    let until_ms = Some(clock.now().as_millisecond() + 90_000);
    assert_eq!(kind, HostErrorKind::RateLimited { until_ms });
    let kind = github.changes("me/app", None).await.result.unwrap_err().kind;
    assert_eq!(kind, HostErrorKind::RateLimited { until_ms: None });
}

#[tokio::test]
async fn a_limit_that_looks_like_a_success_is_found() {
    let (server, github, clock) = pair().await;
    server.open("me/app", open(1, "a", "1"));
    server.fail(&[Fault::LimitInBody]);
    let answer = github.details("me/app", &[1]).await;
    let until_ms = Some(clock.now().as_millisecond() + 3_600_000);
    assert_eq!(answer.result.unwrap_err().kind, HostErrorKind::RateLimited { until_ms });
    assert_eq!(answer.used.unwrap().remaining, 0);
}

#[tokio::test]
async fn an_error_on_a_later_page_loses_nothing() {
    let (server, github, clock) = pair().await;
    server.open("me/app", open(1, "a", "1"));
    let start = github.changes("me/app", None).await.result.unwrap();
    clock.advance(std::time::Duration::from_secs(1));
    (2..=90).for_each(|number| server.open("me/app", open(number, "a", "1")));
    server.fail(&[Fault::OldAnswer, Fault::Status(502, &[], "")]);
    // The first page is an old one, so that the failure hits the next question.
    github.changes("me/app", Some(&start.cursor)).await.result.unwrap();
    let failed = github.changes("me/app", Some(&start.cursor)).await;
    assert_eq!(failed.result.unwrap_err().kind, HostErrorKind::Unavailable);
    let next = github.changes("me/app", Some(&start.cursor)).await.result.unwrap();
    assert_eq!(next.pulls.len(), 90);
}

#[tokio::test(start_paused = true)]
async fn silence_ends_after_a_while() {
    let (server, github, _) = pair().await;
    server.fail(&[Fault::Silence]);
    let error = github.repository("me/app").await.result.unwrap_err();
    assert_eq!((error.kind, error.message.contains("too long")), (HostErrorKind::Unavailable, true));
}

use huxflux_pulls::{CodeHost, HostErrorKind, NewPull, PullState};

use crate::support::pair;

fn new(from: &str, line: &str) -> NewPull {
    let (base, title) = ("main".into(), "Add it".into());
    NewPull { from: from.into(), line: line.into(), base, title, text: "Why".into(), draft: true }
}

#[tokio::test]
async fn it_is_opened_once() {
    let (server, github, _) = pair().await;
    server.add_repository("me/app");
    let made = github.open("me/app", &new("me/app", "fix/a")).await.result.unwrap();
    assert_eq!((made.number, made.state, made.line.as_str()), (1, PullState::Draft, "fix/a"));
    let again = github.open("me/app", &new("me/app", "fix/a")).await;
    assert_eq!(again.result.unwrap(), made);
    assert_eq!(again.used.unwrap().cost, 2);
}

#[tokio::test]
async fn work_from_a_fork_is_opened_where_it_came_from() {
    let (server, github, _) = pair().await;
    server.add_repository("them/app");
    server.fork("me/copy", "them/app");
    let made = github.open("them/app", &new("me/copy", "a")).await.result.unwrap();
    assert_eq!(made.from.as_deref(), Some("me/copy"));
    assert_eq!(made.url, "https://github.com/them/app/pull/1");
}

#[tokio::test]
async fn a_refusal_says_why() {
    let (server, github, _) = pair().await;
    server.add_repository("me/app");
    let error = github.open("me/app", &new("me/app", "nothing")).await.result.unwrap_err();
    assert_eq!(error.kind, HostErrorKind::Conflict);
    assert!(error.message.contains("No commits between main and nothing"), "{}", error.message);
}

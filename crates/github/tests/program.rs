//! Requests through a stand-in for `gh`, which sends them to the server of the test.

use std::{path::Path, sync::Arc};

use huxflux_github::{Github, Program};
use huxflux_pulls::{CodeHost, HostErrorKind};

use crate::support::{clock, pull::open, server::Server};

const PROGRAM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/gh.sh");

fn through(program: &str, domain: &str) -> Github {
    Github::new(domain, Arc::new(Program::at(program, domain)), clock())
}

#[tokio::test]
async fn everything_works_through_the_program() {
    let server = Server::start(clock()).await;
    server.open("me/app", open(1, "a", "1"));
    let github = through(PROGRAM, server.url.trim_start_matches("http://"));
    let first = github.changes("me/app", None).await.result.unwrap();
    assert_eq!(first.pulls.len(), 1);
    let again = github.changes("me/app", Some(&first.cursor)).await;
    assert_eq!(again.used.unwrap().cost, 0, "the version that is known was sent");
    let details = github.details("me/app", &[1]).await.result.unwrap();
    assert_eq!(details[0].summary.commit, first.pulls[0].commit);
    let missing = github.repository("me/none").await;
    assert_eq!(missing.result.unwrap_err().kind, HostErrorKind::NotFound);
}

#[tokio::test]
async fn the_user_hears_how_to_sign_in() {
    assert!(!Path::new("/nowhere/gh").exists());
    for (program, domain) in [(PROGRAM, "signed-out.example"), ("/nowhere/gh", "github.com")] {
        let error = through(program, domain).repository("me/app").await.result.unwrap_err();
        assert_eq!(error.kind, HostErrorKind::NotSignedIn);
        assert!(error.message.contains("gh auth login"), "{}", error.message);
    }
    let error = through(PROGRAM, "offline.example").repository("me/app").await.result.unwrap_err();
    assert_eq!(
        (error.kind, error.message.as_str()),
        (HostErrorKind::Unavailable, "GitHub can't be reached.")
    );
}

use std::time::Duration;

use huxflux_pulls::{
    Author, Check, CheckState, CodeHost, Comment, Details, Merge, Mergeable, PullState, Reason, Review,
    ReviewRequest, ReviewState, Summary,
};

/// The account that the hub is signed in with.
pub const ME: &str = "me";

/// What the next request gets in place of its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Too many requests, for this many seconds if the host says how long.
    Limited(Option<u16>),
    SignedOut,
    NotAllowed,
    Broken,
    /// It does what was asked, but the answer is lost.
    Lost,
    /// Something that isn't its own, such as the page of a network that wants a sign-in.
    Page,
}

/// A server that speaks the API of a code host, and a connection to it. Nothing here may wait for real time.
#[async_trait::async_trait]
pub trait Place: Send + Sync {
    fn host(&self) -> &dyn CodeHost;

    /// Adds a repository whose main line is `main`.
    fn add(&self, repository: &str, parent: Option<&str>);

    fn rename(&self, from: &str, to: &str);

    /// Adds a pull request, or replaces the one with its number. Authors with `is_trusted` may change the repository.
    fn put(&self, repository: &str, pull: Details);

    /// The account of the hub gets every right there is in this repository.
    fn make_administrator(&self, repository: &str);

    /// How many merges the server did.
    fn merges(&self) -> usize;

    /// Everyone who was asked for a review, in order.
    fn asked_reviewers(&self) -> Vec<String>;

    /// Happens once, to the request after so many others.
    fn fail(&self, after: usize, fault: Fault);

    /// How many requests it got since the last call.
    fn requests(&self) -> usize;

    /// The server's time. It passes only with `pass`.
    fn now_ms(&self) -> i64;

    fn pass(&self, time: Duration);

    /// The time that the connection goes by.
    fn asked_at_ms(&self) -> i64 {
        self.now_ms()
    }
}

pub fn author(name: &str, is_trusted: bool) -> Author {
    Author { name: name.into(), is_own: name == ME, is_trusted }
}

pub fn check(name: &str, commit: &str, state: CheckState) -> Check {
    Check { name: name.into(), commit: commit.into(), state, url: None, note: None }
}

/// `id` is also what it says.
pub fn comment(id: &str, author: Author, at_ms: i64) -> Comment {
    Comment { id: id.into(), author, text: format!("about {id}"), url: String::new(), at_ms }
}

pub fn review(name: &str, state: ReviewState, at_ms: i64) -> Review {
    let (id, author) = (format!("{name}-{state:?}"), author(name, true));
    Review { id, author, state, text: String::new(), url: String::new(), at_ms }
}

pub fn asked(name: &str) -> ReviewRequest {
    ReviewRequest { name: Some(name.into()), is_own: name == ME, is_team: false }
}

pub fn merge(mergeable: Mergeable, reasons: &[Reason]) -> Merge {
    Merge { mergeable, reasons: reasons.into(), note: None, is_queued: false }
}

/// An open one that can be merged, from the same repository.
pub fn pull(repository: &str, number: u64, line: &str, commit: &str, at_ms: i64) -> Details {
    let summary = Summary {
        number,
        url: String::new(),
        title: format!("Title {number}"),
        state: PullState::Open,
        author: ME.into(),
        from: Some(repository.into()),
        line: line.into(),
        commit: commit.into(),
        base: "main".into(),
        created_at_ms: at_ms,
        updated_at_ms: at_ms,
        closed_at_ms: None,
        lines: None,
    };
    let (checks, reviews, review_requests, threads, comments) = Default::default();
    let merge = merge(Mergeable::Yes, &[]);
    Details { summary, merge, checks, reviews, review_requests, threads, comments }
}

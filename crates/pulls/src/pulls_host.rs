//! The standard for code hosts. A host only translates: what counts as news, when to ask and what to tell is
//! decided here, so that every host gets the same tested behaviour.

use huxflux_kernel::Used;
use huxflux_protocol::Lines;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::pulls_blockers::{MergeOrder, MergeState, Merging};

/// One code host, with one sign-in. A method may need several requests, and sends them one after the other.
#[async_trait::async_trait]
pub trait CodeHost: Send + Sync + 'static {
    fn describe(&self) -> Description;

    /// The repository at an address that work was published to. `None` if it is on another host.
    fn recognise(&self, address: &str) -> Option<String>;

    /// The repository and number of a pull request, from the address of its page.
    fn recognise_pull(&self, address: &str) -> Option<(String, u64)>;

    /// The name of the limit that a request counts against.
    fn limit_of(&self, request: Request) -> &'static str;

    /// How many pull requests are read together. Fewer if each one takes requests of its own.
    fn details_at_once(&self) -> usize {
        20
    }

    /// Follows a repository that was renamed.
    async fn repository(&self, name: &str) -> Answer<FoundRepository>;

    /// Asks for work to be merged. If there is an open pull request for the same lines already, returns that one, so it
    /// is safe to repeat. Fails with `Conflict` if the host refuses, and says why.
    async fn open(&self, _repository: &str, _new: &NewPull) -> Answer<Summary> {
        cannot(&self.describe())
    }

    /// Makes it a draft, or ready for review. Does nothing if it is that already.
    async fn set_draft(&self, _repository: &str, _number: u64, _is_draft: bool) -> Answer<Summary> {
        cannot(&self.describe())
    }

    /// Asks people for a review, also those who gave one.
    async fn ask_reviewers(&self, _repository: &str, _number: u64, _names: &[String]) -> Answer<()> {
        cannot(&self.describe())
    }

    /// What a merge needs now. It must list everything that stands in the way, also what this user could go past.
    async fn merge_state(&self, _repository: &str, _number: u64) -> Answer<MergeState> {
        cannot(&self.describe())
    }

    /// Merges exactly one commit, and fails with `Outdated` if there is a newer one. Never skips a requirement
    /// that the order doesn't say to skip. If the host can't promise that, it must refuse.
    async fn merge(&self, _repository: &str, _number: u64, _order: &MergeOrder) -> Answer<Merging> {
        cannot(&self.describe())
    }

    /// How a merge is getting on that was still pending.
    async fn merging(&self, _repository: &str, _number: u64, _ticket: &str) -> Answer<Merging> {
        cannot(&self.describe())
    }

    /// Deletes a line that is still at this commit. One that is gone counts as deleted.
    async fn delete_line(&self, _repository: &str, _line: &str, _commit: &str) -> Answer<()> {
        cannot(&self.describe())
    }

    /// The pull requests that changed since the cursor, or the last changed ones without a cursor.
    async fn changes(&self, repository: &str, cursor: Option<&str>) -> Answer<Changes>;

    /// Reads several at once. One that doesn't exist is left out.
    async fn details(&self, repository: &str, numbers: &[u64]) -> Answer<Vec<Details>>;
}

fn cannot<T>(host: &Description) -> Answer<T> {
    let message = format!("{} can't do this from here.", host.name);
    Answer { result: Err(HostError { kind: HostErrorKind::Unsupported, message }), used: None }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Repository,
    Changes,
    Details,
    Open,
    SetDraft,
    AskReviewers,
    MergeState,
    /// Also how it is getting on.
    Merge,
    DeleteLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = CodeHostCapability)]
pub enum HostCapability {
    /// Pull requests can be opened.
    Open,
    /// They can be opened as drafts.
    Draft,
    /// A draft can be made ready for review, and the other way round.
    SetDraft,
    /// People can be asked for a review again.
    AskReviewers,
    Merge,
    /// Someone with the right to do so can merge without what the repository requires.
    MergePastRequirements,
    /// The line can be deleted after a merge.
    DeleteLine,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NewPull {
    /// The repository that has the line. Differs from the one it is opened in for a fork.
    pub from: String,
    pub line: String,
    pub base: String,
    pub title: String,
    pub text: String,
    pub draft: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = CodeHostDescription)]
pub struct Description {
    /// Its domain, such as `code.example.com`.
    pub id: String,
    pub name: String,
    /// The host's own word, such as "merge request".
    pub pull: String,
    pub capabilities: Vec<HostCapability>,
}

#[derive(Clone, Debug)]
pub struct Answer<T> {
    pub result: Result<T, HostError>,
    /// `None` if the host didn't say, for example because it could not be reached.
    pub used: Option<Used>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostError {
    pub kind: HostErrorKind,
    /// For the user. May not contain a token.
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostErrorKind {
    NotFound,
    NotSignedIn,
    /// The sign-in doesn't allow this. Waiting doesn't help.
    NotAllowed,
    /// Without a time, the host didn't say when to try again.
    RateLimited {
        until_ms: Option<i64>,
    },
    Unsupported,
    /// It isn't possible as things are now, such as without any new commit.
    Conflict,
    /// There is a newer commit than the one that was named.
    Outdated,
    /// It can't be reached, is broken or takes too long.
    Unavailable,
}

impl HostErrorKind {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::NotSignedIn => "not_signed_in",
            Self::NotAllowed => "not_allowed",
            Self::RateLimited { .. } => "rate_limited",
            Self::Unsupported => "unsupported",
            Self::Conflict => "conflict",
            Self::Outdated => "newer_commit",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Names are in the form that `recognise` returns.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FoundRepository {
    pub name: String,
    /// The one that a fork was made from.
    pub parent: Option<String>,
    /// Where work is merged into unless someone says otherwise.
    pub main_line: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Changes {
    pub pulls: Vec<Summary>,
    /// Whatever the host needs to answer only with what changed after this.
    pub cursor: String,
    /// False if more changed than the host could list.
    pub is_complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    Draft,
    Open,
    Merged,
    Closed,
}

impl PullState {
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Draft | Self::Open)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullSummary)]
pub struct Summary {
    pub number: u64,
    /// Its page on the code host.
    pub url: String,
    pub title: String,
    pub state: PullState,
    pub author: String,
    /// The repository that has the line. Differs for a fork, and is empty if the fork is gone.
    pub from: Option<String>,
    pub line: String,
    /// The newest commit of the line.
    pub commit: String,
    /// The line it is to be merged into.
    pub base: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub closed_at_ms: Option<i64>,
    /// All that it changes. Missing if the code host doesn't say, or hasn't been asked yet. After a new commit, it
    /// can be that of the last one for a moment.
    #[serde(default)]
    pub lines: Option<Lines>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Details {
    pub summary: Summary,
    pub merge: Merge,
    /// Of the newest commit only.
    pub checks: Vec<Check>,
    pub reviews: Vec<Review>,
    /// Who was asked for a review and hasn't given it yet.
    #[serde(default)]
    pub review_requests: Vec<ReviewRequest>,
    pub threads: Vec<Thread>,
    /// Those that are not in a thread.
    pub comments: Vec<Comment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mergeable {
    Yes,
    No,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PullReason)]
pub enum Reason {
    Conflicts,
    ChecksFailing,
    ChecksPending,
    ReviewNeeded,
    ChangesRequested,
    ThreadsOpen,
    Behind,
    Draft,
    /// It isn't merged at once, but when it is its turn.
    MergeQueue,
    NotAllowed,
    Other,
}

impl Reason {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Conflicts => "conflicts",
            Self::ChecksFailing => "checks_failing",
            Self::ChecksPending => "checks_pending",
            Self::ReviewNeeded => "review_needed",
            Self::ChangesRequested => "changes_requested",
            Self::ThreadsOpen => "threads_open",
            Self::Behind => "behind",
            Self::Draft => "draft",
            Self::MergeQueue => "merge_queue",
            Self::NotAllowed => "not_allowed",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullMerge)]
pub struct Merge {
    pub mergeable: Mergeable,
    /// Why not.
    pub reasons: Vec<Reason>,
    /// The host's own words for `other` and `unknown`.
    pub note: Option<String>,
    /// It waits in the host's merge queue.
    #[serde(default)]
    pub is_queued: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PullCheckState)]
pub enum CheckState {
    Pending,
    Passed,
    Failed,
    Cancelled,
    Skipped,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullCheck)]
pub struct Check {
    pub name: String,
    pub commit: String,
    pub state: CheckState,
    pub url: Option<String>,
    /// The host's own word for `unknown`.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullAuthor)]
pub struct Author {
    pub name: String,
    /// The hub is signed in as this account.
    pub is_own: bool,
    /// May change the repository, or is an app that was added to it.
    pub is_trusted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PullReviewState)]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    Commented,
    Dismissed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullReview)]
pub struct Review {
    pub id: String,
    pub author: Author,
    pub state: ReviewState,
    pub text: String,
    pub url: String,
    pub at_ms: i64,
}

/// Someone who was asked for a review and hasn't given it yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullReviewRequest)]
pub struct ReviewRequest {
    /// Missing if the host doesn't say it, as for some teams.
    pub name: Option<String>,
    /// The user of this hub, by their account on the code host. Nobody knows whether they are in a team.
    pub is_own: bool,
    pub is_team: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullThread)]
pub struct Thread {
    pub id: String,
    pub is_resolved: bool,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub comments: Vec<Comment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullComment)]
pub struct Comment {
    pub id: String,
    pub author: Author,
    pub text: String,
    pub url: String,
    pub at_ms: i64,
}

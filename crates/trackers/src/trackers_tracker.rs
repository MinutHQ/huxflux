//! The standard for issue trackers. A tracker only translates: when to ask, what to send and who decides is the
//! same for all of them, and is decided here.

use std::sync::Arc;

use huxflux_kernel::{ApiKey, Error, Result, Used};
use huxflux_tasks::Progress;
use serde::{Deserialize, Serialize};
use url::Url;
use utoipa::ToSchema;

use crate::trackers_model::Filter;

#[async_trait::async_trait]
pub trait Tracker: Send + Sync + 'static {
    fn describe(&self) -> TrackerInfo;

    /// The key of the issue at this address. `None` if it is somewhere else.
    fn recognise(&self, access: &Access, address: &Url) -> Option<String>;

    /// Who the key belongs to. The other methods get this in `access.person`.
    async fn person(&self, access: &Access) -> Answer<Person>;

    /// Reads several at once, by ID or key.
    async fn issues(&self, access: &Access, ids: &[String]) -> Answer<Issues>;

    /// Unfinished issues that match one of the filters, and changed within this time if there is one.
    async fn matching(
        &self,
        access: &Access,
        filters: &[Filter],
        changed_within_ms: Option<i64>,
        page: Option<&str>,
    ) -> Answer<Page>;

    /// The newest ones, in any order.
    async fn comments(&self, access: &Access, issue: &str) -> Answer<Vec<IssueComment>>;

    /// Says which state it is in now. Use `pick` to choose one.
    async fn move_issue(&self, access: &Access, issue: &str, to: &Target) -> Answer<IssueState>;

    /// Returns its ID. `once` is the same if this comment is sent again, for trackers that can refuse repeats.
    async fn comment(&self, access: &Access, issue: &str, once: &str, text: &str) -> Answer<String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct TrackerInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// Every customer has an address of its own.
    pub needs_address: bool,
    /// The key works only together with the name of its account, such as an email address.
    pub needs_account: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub address: Option<Url>,
    pub account: Option<String>,
    pub key: ApiKey,
    /// The ID of the person that the key belongs to.
    pub person: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub id: String,
    pub key: String,
    pub url: String,
    pub title: String,
    pub text: String,
    pub state: IssueState,
    pub priority: Option<String>,
    pub labels: Vec<String>,
    /// Names and keys of the projects and teams it belongs to.
    pub projects: Vec<String>,
    /// Assigned to the person that the key belongs to.
    pub is_mine: bool,
    /// Another one after every change, also after a new comment.
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueState {
    pub name: String,
    pub progress: Progress,
}

/// Those in neither list don't exist, or can't be seen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Issues {
    pub found: Vec<Issue>,
    /// IDs that couldn't be read this time.
    pub failed: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub issues: Vec<Issue>,
    /// Missing on the last page.
    pub next: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueComment {
    pub id: String,
    pub author: String,
    /// By the person that the key belongs to.
    pub is_own: bool,
    pub text: String,
    pub at_ms: i64,
}

/// Where an issue should be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub progress: Progress,
    /// The state that the user chose for this.
    pub name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Answer<T> {
    pub result: Result<T, TrackerError>,
    /// `None` if the tracker didn't say.
    pub used: Option<Used>,
}

impl<T> Answer<T> {
    pub(crate) fn map<U>(self, change: impl FnOnce(T) -> U) -> Answer<U> {
        Answer { result: self.result.map(change), used: self.used }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerError {
    pub kind: TrackerErrorKind,
    /// For the user. May not contain the key.
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackerErrorKind {
    NotFound,
    NotSignedIn,
    /// The account may not do this. Waiting doesn't help.
    NotAllowed,
    /// Without a time, the tracker didn't say when to try again.
    RateLimited {
        until_ms: Option<i64>,
    },
    /// It understood the request, but can't do it, such as moving to a state that doesn't exist.
    Refused,
    /// It can't be reached, is broken or takes too long. What was sent may have arrived.
    Unavailable,
}

impl TrackerErrorKind {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::NotSignedIn => "not_signed_in",
            Self::NotAllowed => "not_allowed",
            Self::RateLimited { .. } => "rate_limited",
            Self::Refused => "refused",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Clone, Default)]
pub struct Trackers(Arc<Vec<Box<dyn Tracker>>>);

impl Trackers {
    pub fn new(trackers: Vec<Box<dyn Tracker>>) -> Self {
        Self(Arc::new(trackers))
    }

    pub(crate) fn find(&self, id: &str) -> Result<&dyn Tracker> {
        let unknown = || Error::invalid("unknown_tracker", "This hub doesn't know this issue tracker.");
        self.0.iter().find(|tracker| tracker.describe().id == id).map(Box::as_ref).ok_or_else(unknown)
    }

    pub(crate) fn describe(&self) -> Vec<TrackerInfo> {
        self.0.iter().map(|tracker| tracker.describe()).collect()
    }
}

/// The state to move to, of those that the issue can take now. The first of several that fit wins.
pub fn pick<'a, T>(states: &'a [(IssueState, T)], to: &Target) -> Result<&'a T, TrackerError> {
    let fits = |state: &IssueState| match &to.name {
        Some(name) => state.name.eq_ignore_ascii_case(name),
        None => state.progress == to.progress,
    };
    let found = states.iter().find(|(state, _)| fits(state)).map(|(_, value)| value);
    found.ok_or_else(|| {
        let message = match &to.name {
            Some(name) => format!("The issue can't be moved to \"{name}\"."),
            None => "The tracker has no state for this that the issue can be moved to. Choose one.".into(),
        };
        TrackerError { kind: TrackerErrorKind::Refused, message }
    })
}

/// `WEB-12`, if that is all there is.
pub fn find_key(text: &str) -> Option<String> {
    let text = text.trim();
    let (project, number) = text.rsplit_once('-')?;
    let is_project = project.starts_with(|letter: char| letter.is_ascii_alphabetic())
        && project.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_');
    let is_number = !number.is_empty() && number.chars().all(|letter| letter.is_ascii_digit());
    (is_project && is_number).then(|| text.to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_that_the_user_chose_is_never_replaced_by_another() {
        let state = |name: &str, progress| (IssueState { name: name.into(), progress }, name.to_owned());
        let states = [
            state("Doing", Progress::Started),
            state("In review", Progress::Started),
            state("Done", Progress::Done),
        ];
        let picked = |progress, name: Option<&str>| {
            pick(&states, &Target { progress, name: name.map(Into::into) }).ok().map(String::as_str)
        };
        assert_eq!(picked(Progress::Started, None), Some("Doing"));
        assert_eq!(picked(Progress::Done, Some("in REVIEW")), Some("In review"));
        assert_eq!(picked(Progress::Done, Some("Shipped")), None);
        assert_eq!(picked(Progress::Closed, None), None);
    }

    #[test]
    fn keys_stand_alone() {
        assert_eq!(find_key(" web-12 ").as_deref(), Some("WEB-12"));
        assert_eq!(find_key("A_1-7").as_deref(), Some("A_1-7"));
        for wrong in ["12", "WEB-", "-1", "1WEB-1", "WEB-1a", "fix WEB-1", "https://x/WEB-1", "WEB-12-1"] {
            assert_eq!(find_key(wrong), None, "{wrong}");
        }
    }
}

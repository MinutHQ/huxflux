//! Why something didn't work, as a value that an app can show.

use std::fmt;

use huxflux_kernel::Error;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tokio::task::JoinError;

pub type Result<T, E = Problem> = std::result::Result<T, E>;

/// `code` is for the app and never changes. `message` is for people. The README lists the codes that aren't the hub's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub code: String,
    pub message: String,
}

/// A request that didn't work.
#[derive(Clone, Debug)]
pub(crate) enum Failure {
    /// Nobody knows whether the hub got it.
    NoAnswer(Problem),
    Refused(StatusCode, Problem),
}

impl Problem {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into() }
    }

    pub(crate) fn unavailable(why: impl fmt::Display) -> Self {
        Self::new("hub_unavailable", format!("The hub can't be reached. {why}"))
    }

    pub(crate) fn storage(why: impl fmt::Display) -> Self {
        Self::new("storage", format!("This device couldn't save or read something. {why}"))
    }

    pub(crate) fn internal(why: impl fmt::Display) -> Self {
        tracing::error!("a mistake in the SDK: {why}");
        Self::new("internal", "Something went wrong in the app.")
    }

    /// Of work that ended without a result.
    pub(crate) fn of(ended: JoinError) -> Self {
        if ended.is_panic() {
            return Self::internal(ended);
        }
        Self::new("closed", "The app has closed this hub.")
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for Problem {}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        tracing::debug!("{error}");
        Self::new(error.code(), error.message())
    }
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::NoAnswer(problem) | Failure::Refused(_, problem) => problem,
        }
    }
}

impl Failure {
    /// Whether the same request can work later.
    pub(crate) fn can_pass(&self) -> bool {
        match self {
            Self::NoAnswer(_) => true,
            Self::Refused(status, _) => status.is_server_error() || *status == StatusCode::TOO_MANY_REQUESTS,
        }
    }
}

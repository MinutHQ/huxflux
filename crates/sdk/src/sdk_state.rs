//! Whether an app can reach its hub, and what the user has to do if it can't.

use url::Url;

use crate::sdk_problem::Problem;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubState {
    /// It tries again by itself. `problem` says why it didn't work the last time.
    Connecting {
        problem: Option<Problem>,
    },
    Connected {
        through_relay: bool,
    },
    /// The hub doesn't know this app, such as after the user has removed it there. Pair again.
    NotPaired,
    /// The relay asks who the user is. Use `Sdk::sign_in`.
    SignInNeeded {
        relay: Url,
    },
    /// The user has to update the app.
    AppTooOld,
}

impl HubState {
    /// `None` if it is connected, or nobody knows yet.
    pub(crate) fn problem(&self) -> Option<Problem> {
        match self {
            Self::Connecting { problem } => problem.clone(),
            Self::Connected { .. } => None,
            Self::NotPaired => {
                Some(Problem::new("not_paired", "This app isn't paired with the hub any more."))
            }
            Self::SignInNeeded { .. } => {
                Some(Problem::new("sign_in_required", "Sign in to the relay first."))
            }
            Self::AppTooOld => {
                Some(Problem::new("app_too_old", "This app is too old for the hub. Update it."))
            }
        }
    }
}

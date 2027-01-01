//! What happens when the user's plan with a harness is used up. The user chooses: wait, or use another harness.

use huxflux_kernel::{Account, AgentId, Error, Result, TurnId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::agents_seat::Seat;

/// The code of a turn that failed for this reason.
pub const USAGE_LIMIT: &str = "usage_limit";
/// Clocks differ, and some harnesses round the time.
const MARGIN_MS: i64 = 60 * 1000;

/// Messages stay in the queue until it is over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct UsageLimit {
    /// The turn that it interrupted.
    pub turn: TurnId,
    pub harness: String,
    /// Another account of the same coding agent can go on.
    pub account: Account,
    /// Missing if the harness didn't say. Then nobody knows, and it can't continue by itself.
    pub resets_at_ms: Option<i64>,
    /// The user chose to wait. Otherwise the user is asked.
    pub waiting: bool,
}

/// To use another harness instead, change it. To give up the interrupted work, stop the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LimitChoice {
    /// Continue by itself when the limit resets.
    Wait,
    /// Don't continue by itself. The question is open again.
    StopWaiting,
    /// Continue now, such as after a change of plan or model.
    TryNow,
}

#[derive(Clone, Debug)]
pub(crate) struct Interrupted {
    pub(crate) agent: AgentId,
    pub(crate) limit: UsageLimit,
}

impl UsageLimit {
    pub(crate) fn seat(&self) -> Seat {
        Seat { harness: self.harness.clone(), account: self.account }
    }

    /// `None` if it doesn't continue by itself.
    pub(crate) fn continues_at_ms(&self) -> Option<i64> {
        self.resets_at_ms.filter(|_| self.waiting).map(|at| at.saturating_add(MARGIN_MS))
    }

    pub(crate) fn wait(self) -> Result<Self> {
        if self.resets_at_ms.is_none() {
            let text =
                "The coding agent didn't say when its limit resets. Try again later, or use another one.";
            return Err(Error::conflict("reset_unknown", text));
        }
        Ok(Self { waiting: true, ..self })
    }
}

pub(crate) fn no_limit() -> Error {
    Error::conflict("no_usage_limit", "This agent isn't held up by a usage limit.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(resets_at_ms: Option<i64>, waiting: bool) -> UsageLimit {
        UsageLimit {
            turn: TurnId::generate(),
            harness: "claude".into(),
            account: Account::First,
            resets_at_ms,
            waiting,
        }
    }

    #[test]
    fn it_continues_by_itself_only_if_the_user_waits_and_the_time_is_known() {
        assert_eq!(limit(Some(5), true).continues_at_ms(), Some(5 + MARGIN_MS));
        assert_eq!(limit(Some(5), false).continues_at_ms(), None);
        assert_eq!(limit(None, true).continues_at_ms(), None);
        assert_eq!(limit(Some(i64::MAX), true).continues_at_ms(), Some(i64::MAX));
    }

    #[test]
    fn an_unknown_time_is_never_guessed() {
        assert!(limit(Some(5), false).wait().unwrap().waiting);
        assert_eq!(limit(None, false).wait().unwrap_err().code(), "reset_unknown");
    }
}

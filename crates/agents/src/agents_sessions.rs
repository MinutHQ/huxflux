//! What a harness knows of a conversation that others may have continued.

use huxflux_kernel::{Account, AgentId, ProjectId, TurnId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HarnessSession {
    /// Missing before the first turn. Then the harness knows nothing.
    pub(crate) session: Option<String>,
    /// The next turn starts a new session, from this moment of that one.
    pub(crate) fork_at: Option<String>,
    /// The newest entry of the transcript that it knows.
    pub(crate) seen: u64,
    pub(crate) tokens: Option<u64>,
    /// The most that its model can hold.
    #[serde(default)]
    pub(crate) size: Option<u64>,
}

/// Who a turn belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnPlace {
    pub turn: TurnId,
    pub agent: AgentId,
    pub harness: String,
    pub account: Account,
    /// Where the agent is now.
    pub project: Option<ProjectId>,
}

/// How full the memory of an agent is, in tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Context {
    pub tokens: u64,
    /// Missing if the harness didn't say.
    pub size: Option<u64>,
}

/// How a turn went that the harness confirmed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TurnResult {
    pub(crate) handover: bool,
    pub(crate) finished: bool,
    pub(crate) replied: bool,
}

/// What a harness reads again on its next turn, because none of it is in a cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct SwitchCost {
    /// Everything. Missing if the harness didn't say how long its own session is.
    pub tokens: Option<u64>,
    /// The part that is handed over. This is an estimate, of about four bytes per token.
    pub handover_tokens: u64,
}

impl HarnessSession {
    /// Before a turn. What it has seen only counts with a session.
    pub(crate) fn opened(self) -> Self {
        if self.session.is_some() { self } else { Self::default() }
    }

    pub(crate) fn needs_handover(&self, newest: u64) -> bool {
        self.seen < newest
    }

    /// If it may never have read the handover, it gets it again. A new session then starts from nothing.
    pub(crate) fn after(self, turn: TurnResult, newest: u64) -> Self {
        let is_lost = turn.handover && !turn.finished && !turn.replied;
        match (is_lost, self.seen) {
            (false, _) => Self { seen: newest, ..self },
            (true, 0) => Self::default(),
            (true, _) => self,
        }
    }

    pub(crate) fn cost(&self, handover_bytes: usize) -> SwitchCost {
        let handover_tokens = (handover_bytes as u64).div_ceil(4);
        let own = if self.seen == 0 { Some(0) } else { self.tokens };
        SwitchCost { tokens: own.map(|own| own + handover_tokens), handover_tokens }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(seen: u64) -> HarnessSession {
        HarnessSession { session: Some("s".into()), fork_at: None, seen, tokens: Some(1000), size: None }
    }

    #[test]
    fn a_harness_without_a_session_knows_nothing() {
        let lost = HarnessSession { session: None, ..session(5) };
        assert_eq!(lost.opened(), HarnessSession::default());
        assert_eq!(session(5).opened(), session(5));
        assert!(session(4).needs_handover(5));
        assert!(!session(5).needs_handover(5));
    }

    #[test]
    fn a_handover_counts_only_if_the_agent_surely_got_it() {
        let result = |handover, finished, replied| TurnResult { handover, finished, replied };
        for (turn, seen) in [
            (result(false, false, false), 9),
            (result(true, true, false), 9),
            (result(true, false, true), 9),
            (result(true, false, false), 5),
        ] {
            assert_eq!(session(5).after(turn, 9), session(seen), "{turn:?}");
        }
        assert_eq!(session(0).after(result(true, false, false), 9), HarnessSession::default());
    }

    #[test]
    fn the_cost_is_the_old_session_and_the_handover() {
        let cost = |tokens, handover_tokens| SwitchCost { tokens, handover_tokens };
        assert_eq!(session(5).cost(41), cost(Some(1011), 11));
        assert_eq!(HarnessSession::default().cost(40), cost(Some(10), 10));
        let unknown = HarnessSession { tokens: None, ..session(5) };
        assert_eq!(unknown.cost(40), cost(None, 10));
    }
}

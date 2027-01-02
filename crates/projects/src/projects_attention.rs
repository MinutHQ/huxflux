//! What a project needs from the user. Pure.

use huxflux_agents::Tokens;
use serde::Serialize;
use utoipa::ToSchema;

use crate::projects_model::{ProjectRecord, ProjectState};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
// Tasks have a type of this name too, and the description of the API would mix them up.
#[schema(as = ProjectAttention)]
pub enum Attention {
    /// The leader waits for an answer to its proposal.
    Proposal,
    /// All tokens are used up, so nothing starts any more.
    TokensUsedUp,
    /// The leader's workspace or machine was removed. Choose another one.
    LeaderGone,
    /// All tasks are done and the leader has reported. Look at the result, then close the project or say
    /// what comes next.
    GoalReached,
}

pub(crate) fn needs_attention(
    record: &ProjectRecord,
    used: Tokens,
    leader_is_active: bool,
) -> Option<Attention> {
    if record.state == ProjectState::Closed {
        None
    } else if !leader_is_active {
        Some(Attention::LeaderGone)
    } else if record.proposal.is_some() {
        Some(Attention::Proposal)
    } else if record.state == ProjectState::Active && record.reached.is_some_and(|reached| !reached.is_seen) {
        Some(Attention::GoalReached)
    } else if record.tokens.is_some_and(|most| used.new >= most) {
        Some(Attention::TokensUsedUp)
    } else {
        None
    }
}

/// While there is still enough left to finish something or ask for more.
pub(crate) fn runs_low(used: Tokens, most: u64) -> bool {
    used.new >= most / 5 * 4
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{projects_model::tests::record, projects_proposal::Proposal, projects_reached::Reached};

    #[test]
    fn a_project_says_what_it_needs_from_the_user() {
        let used = |new| Tokens { new, cached: 1000 };
        let proposal =
            Proposal { name: "x".into(), goal: "y".into(), workers: 1, tokens: None, uses: Vec::new() };
        let proposed = ProjectRecord { proposal: Some(proposal), ..record() };
        let reached = |is_seen| ProjectRecord { reached: Some(Reached { at_ms: 1, is_seen }), ..record() };
        for (record, tokens, active, expected) in [
            (reached(false), 100, true, Some(Attention::GoalReached)),
            (reached(true), 0, true, None),
            (ProjectRecord { state: ProjectState::Paused, ..reached(false) }, 0, true, None),
            (record(), 99, true, None),
            (record(), 100, true, Some(Attention::TokensUsedUp)),
            (proposed.clone(), 100, true, Some(Attention::Proposal)),
            (proposed.clone(), 0, false, Some(Attention::LeaderGone)),
            (ProjectRecord { state: ProjectState::Closed, ..proposed }, 100, false, None),
        ] {
            assert_eq!(needs_attention(&record, used(tokens), active), expected, "{record:?}");
        }
        assert!(!runs_low(used(79), 100) && runs_low(used(80), 100));
    }
}

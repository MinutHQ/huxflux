use serde::Serialize;
use utoipa::ToSchema;

use crate::{agents_turn::TurnState, agents_usage::UsageLimit};

/// What an agent is doing. Clients show this and never work it out themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Idle,
    /// Waits for its workspace.
    Queued,
    Starting,
    Working,
    WaitingForUser,
    Stopping,
    /// Its harness has no usage left, and the user hasn't chosen what to do.
    UsageLimit,
    /// It continues by itself when the usage limit resets.
    WaitingForReset,
    /// Its machine is changing the files back to an earlier moment.
    GoingBack,
    /// It has a turn, but its machine isn't connected, so the turn may still be running.
    Unreachable,
}

pub(crate) fn activity(
    turn: Option<TurnState>,
    limit: Option<&UsageLimit>,
    is_moving: bool,
    connected: bool,
) -> Activity {
    match turn {
        None if is_moving => Activity::GoingBack,
        None if limit.is_some_and(|limit| limit.waiting) => Activity::WaitingForReset,
        None if limit.is_some() => Activity::UsageLimit,
        None | Some(TurnState::Finished | TurnState::Failed | TurnState::Stopped) => Activity::Idle,
        Some(_) if !connected => Activity::Unreachable,
        Some(TurnState::Queued) => Activity::Queued,
        Some(TurnState::Starting) => Activity::Starting,
        Some(TurnState::Working) => Activity::Working,
        Some(TurnState::WaitingForUser) => Activity::WaitingForUser,
        Some(TurnState::Stopping) => Activity::Stopping,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_is_working_exactly_while_it_has_a_turn() {
        for state in TurnState::ALL {
            assert_eq!(
                activity(Some(state), None, false, true) == Activity::Idle,
                state.has_ended(),
                "{state:?}"
            );
            let offline = if state.has_ended() { Activity::Idle } else { Activity::Unreachable };
            assert_eq!(activity(Some(state), None, false, false), offline, "{state:?}");
        }
        assert_eq!(activity(None, None, false, false), Activity::Idle);
        assert_eq!(activity(None, None, true, true), Activity::GoingBack);
    }
}

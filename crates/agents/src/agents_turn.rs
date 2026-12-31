//! What can happen to a turn. Every change to its state goes through `next`.

use serde::Serialize;
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TurnState {
    /// Waits for the workspace.
    Queued,
    /// Sent to the machine, which hasn't confirmed it.
    Starting,
    Working,
    WaitingForUser,
    Stopping,
    Finished,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Sent,
    /// Its machine is gone, and nothing says that it began.
    Returned,
    Confirmed,
    Asked,
    Answered {
        more_open: bool,
    },
    StopRequested,
    Finished,
    Failed,
    Stopped,
}

impl TurnState {
    pub(crate) const ALL: [Self; 8] = [
        Self::Queued,
        Self::Starting,
        Self::Working,
        Self::WaitingForUser,
        Self::Stopping,
        Self::Finished,
        Self::Failed,
        Self::Stopped,
    ];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Starting => "starting",
            Self::Working => "working",
            Self::WaitingForUser => "waiting_for_user",
            Self::Stopping => "stopping",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }

    pub const fn has_ended(self) -> bool {
        matches!(self, Self::Finished | Self::Failed | Self::Stopped)
    }
}

/// `None` means that this can't happen now.
pub(crate) const fn next(state: TurnState, change: Change) -> Option<TurnState> {
    use TurnState::{Failed, Finished, Queued, Starting, Stopped, Stopping, WaitingForUser, Working};
    Some(match (state, change) {
        (Queued, Change::Sent) => Starting,
        (Starting, Change::Returned) => Queued,
        (Queued, Change::StopRequested) => Stopped,
        (Working | WaitingForUser, Change::Asked)
        | (WaitingForUser, Change::Answered { more_open: true }) => WaitingForUser,
        (Starting, Change::Confirmed) | (WaitingForUser, Change::Answered { more_open: false }) => Working,
        (Starting | Working | WaitingForUser | Stopping, Change::StopRequested)
        | (Stopping, Change::Confirmed | Change::Asked) => Stopping,
        (Working | WaitingForUser | Stopping, Change::Finished) => Finished,
        // It ended because the user wanted it to, whatever the harness calls it.
        (Stopping, Change::Failed) | (Starting | Working | WaitingForUser | Stopping, Change::Stopped) => {
            Stopped
        }
        (Queued | Starting | Working | WaitingForUser, Change::Failed) => Failed,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGES: [Change; 10] = [
        Change::Sent,
        Change::Confirmed,
        Change::Asked,
        Change::Answered { more_open: true },
        Change::Answered { more_open: false },
        Change::StopRequested,
        Change::Finished,
        Change::Failed,
        Change::Stopped,
        Change::Returned,
    ];

    #[test]
    fn every_state_and_change_is_decided() {
        use TurnState::{Failed, Finished, Queued, Starting, Stopped, Stopping, WaitingForUser, Working};
        let (no, waiting) = (None, Some(WaitingForUser));
        #[rustfmt::skip]
        let table = [
            // sent, confirmed, asked, answered (more open), answered, stop requested, finished, failed, stopped, returned
            (Queued, [Some(Starting), no, no, no, no, Some(Stopped), no, Some(Failed), no, no]),
            (Starting, [no, Some(Working), no, no, no, Some(Stopping), no, Some(Failed), Some(Stopped), Some(Queued)]),
            (Working, [no, no, waiting, no, no, Some(Stopping), Some(Finished), Some(Failed), Some(Stopped), no]),
            (WaitingForUser, [no, no, waiting, waiting, Some(Working), Some(Stopping), Some(Finished), Some(Failed), Some(Stopped), no]),
            (Stopping, [no, Some(Stopping), Some(Stopping), no, no, Some(Stopping), Some(Finished), Some(Stopped), Some(Stopped), no]),
            (Finished, [no; 10]),
            (Failed, [no; 10]),
            (Stopped, [no; 10]),
        ];
        assert_eq!(table.map(|(state, _)| state), TurnState::ALL);
        for (state, expected) in table {
            assert_eq!(CHANGES.map(|change| next(state, change)), expected, "{state:?}");
        }
    }

    #[test]
    fn stop_always_leads_to_an_end() {
        for state in TurnState::ALL.into_iter().filter(|state| !state.has_ended()) {
            let stopping = next(state, Change::StopRequested);
            let ended = match stopping {
                Some(TurnState::Stopping) => next(TurnState::Stopping, Change::Stopped),
                other => other,
            };
            assert_eq!(ended, Some(TurnState::Stopped), "{state:?}");
        }
    }
}

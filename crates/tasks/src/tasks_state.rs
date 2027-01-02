//! How a task moves from planned to done. Pure.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What is saved. Whether an open task is ready depends on others, so that is worked out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    Open,
    Working,
    Blocked,
    Checking,
    Done,
    /// It won't be done.
    Closed,
}

impl Stage {
    pub(crate) const ALL: [Self; 6] =
        [Self::Open, Self::Working, Self::Blocked, Self::Checking, Self::Done, Self::Closed];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Checking => "checking",
            Self::Done => "done",
            Self::Closed => "closed",
        }
    }

    /// A worker is on it.
    pub(crate) const fn is_active(self) -> bool {
        matches!(self, Self::Working | Self::Blocked | Self::Checking)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// Waits for other tasks.
    Planned,
    Ready,
    Working,
    Blocked,
    Checking,
    Done,
    /// It won't be done.
    Closed,
}

impl TaskState {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Ready => "ready",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Checking => "checking",
            Self::Done => "done",
            Self::Closed => "closed",
        }
    }
}

pub(crate) const fn state(stage: Stage, waits: bool) -> TaskState {
    match stage {
        Stage::Open if waits => TaskState::Planned,
        Stage::Open => TaskState::Ready,
        Stage::Working => TaskState::Working,
        Stage::Blocked => TaskState::Blocked,
        Stage::Checking => TaskState::Checking,
        Stage::Done => TaskState::Done,
        Stage::Closed => TaskState::Closed,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Assign,
    Check,
    Pass,
    Fail,
    Block,
    Continue,
    /// The user decides that it is done.
    Finish,
    Close,
    Reopen,
    /// Done, but its work needs changes before it can be used.
    Return,
}

pub(crate) const fn next(stage: Stage, step: Step) -> Option<Stage> {
    use Stage::{Blocked, Checking, Closed, Done, Open, Working};
    match (step, stage) {
        (Step::Assign, Open | Working | Blocked | Checking)
        | (Step::Fail, Checking)
        | (Step::Continue, Blocked)
        | (Step::Return, Done) => Some(Working),
        (Step::Check, Working) => Some(Checking),
        (Step::Block, Working | Checking) => Some(Blocked),
        (Step::Pass, Checking) | (Step::Finish, Open | Working | Blocked | Checking) => Some(Done),
        (Step::Close, Open | Working | Blocked | Checking) => Some(Closed),
        (Step::Reopen, Done | Closed) => Some(Open),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Stage::*, *};

    #[test]
    fn a_task_moves_only_as_planned() {
        // For each step, where every stage leads, in the order of `Stage::ALL`.
        let table = [
            (Step::Assign, [Some(Working), Some(Working), Some(Working), Some(Working), None, None]),
            (Step::Check, [None, Some(Checking), None, None, None, None]),
            (Step::Pass, [None, None, None, Some(Done), None, None]),
            (Step::Fail, [None, None, None, Some(Working), None, None]),
            (Step::Block, [None, Some(Blocked), None, Some(Blocked), None, None]),
            (Step::Continue, [None, None, Some(Working), None, None, None]),
            (Step::Finish, [Some(Done), Some(Done), Some(Done), Some(Done), None, None]),
            (Step::Close, [Some(Closed), Some(Closed), Some(Closed), Some(Closed), None, None]),
            (Step::Reopen, [None, None, None, None, Some(Open), Some(Open)]),
            (Step::Return, [None, None, None, None, Some(Working), None]),
        ];
        for (step, expected) in table {
            assert_eq!(Stage::ALL.map(|stage| next(stage, step)), expected, "{step:?}");
        }
    }

    #[test]
    fn only_an_open_task_waits_for_others() {
        for stage in Stage::ALL {
            let (waiting, not) = (state(stage, true), state(stage, false));
            assert_eq!(waiting != not, stage == Open, "{stage:?}");
        }
        assert_eq!((state(Open, true), state(Open, false)), (TaskState::Planned, TaskState::Ready));
    }
}

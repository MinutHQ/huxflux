//! When the user should look at a task. Always worked out and never saved, so it can't be out of date.

use huxflux_agents::Activity;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    tasks_checks::CheckState,
    tasks_model::{Blocked, Unblocker},
    tasks_state::TaskState,
};

/// Why the user should look at a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    /// It is blocked, and only the user can let it go on.
    Blocked,
    /// The work waits for the user's review.
    Review,
    /// The worker asks something.
    Question,
    /// The worker asks for permission.
    Approval,
    /// The worker has stopped, but hasn't said that the task is finished.
    WorkerStopped,
    /// The worker's workspace or machine was removed.
    WorkerGone,
    /// It depends on a task that was closed.
    NeverReady,
    /// The hub couldn't tell in which repository it belongs.
    Repository,
    /// Its issue is done, closed or deleted, but its worker goes on. Close the task, or say that it goes on.
    IssueOver,
}

/// What the agent does now, if it can still do anything.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkerNow {
    pub(crate) activity: Option<Activity>,
    pub(crate) asks_permission: bool,
}

pub(crate) fn needs_attention(
    state: TaskState,
    blocked: Option<&Blocked>,
    check: Option<CheckState>,
    worker: Option<WorkerNow>,
    never_ready: bool,
    asks_repository: bool,
) -> Option<Attention> {
    let waits_for_user = blocked.is_some_and(|blocked| blocked.waits_for == Unblocker::User);
    match state {
        TaskState::Planned if never_ready => return Some(Attention::NeverReady),
        TaskState::Planned | TaskState::Ready if asks_repository => return Some(Attention::Repository),
        TaskState::Blocked if waits_for_user => return Some(Attention::Blocked),
        TaskState::Checking if check == Some(CheckState::Review) => return Some(Attention::Review),
        TaskState::Working | TaskState::Checking | TaskState::Blocked => {}
        _ => return None,
    }
    let worker = worker?;
    match worker.activity {
        None => Some(Attention::WorkerGone),
        Some(Activity::WaitingForUser) => Some(Attention::Question),
        _ if worker.asks_permission => Some(Attention::Approval),
        Some(Activity::Idle) if state == TaskState::Working => Some(Attention::WorkerStopped),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(state: TaskState, activity: Option<Activity>, asks_permission: bool) -> Option<Attention> {
        needs_attention(state, None, None, Some(WorkerNow { activity, asks_permission }), false, false)
    }

    #[test]
    fn a_task_calls_for_the_user_only_when_nobody_else_can_help() {
        let blocked = |waits_for| Blocked { reason: "why".into(), waits_for, by: "user".into() };
        let busy = Some(WorkerNow { activity: Some(Activity::Working), asks_permission: false });
        let of = |state, blocked: Option<&Blocked>, check| {
            needs_attention(state, blocked, check, busy, false, false)
        };
        assert_eq!(of(TaskState::Blocked, Some(&blocked(Unblocker::User)), None), Some(Attention::Blocked));
        assert_eq!(of(TaskState::Blocked, Some(&blocked(Unblocker::Leader)), None), None);
        assert_eq!(of(TaskState::Checking, None, Some(CheckState::Review)), Some(Attention::Review));
        assert_eq!(of(TaskState::Checking, None, Some(CheckState::Running)), None);
        assert_eq!(of(TaskState::Working, None, Some(CheckState::Failed)), None);
    }

    #[test]
    fn a_worker_that_waits_is_noticed() {
        use TaskState::{Blocked, Checking, Done, Working};
        for (state, activity, asks, expected) in [
            (Working, Some(Activity::Idle), false, Some(Attention::WorkerStopped)),
            (Working, Some(Activity::Idle), true, Some(Attention::Approval)),
            (Working, Some(Activity::Queued), false, None),
            (Working, Some(Activity::Unreachable), false, None),
            (Checking, Some(Activity::Idle), false, None),
            (Checking, None, false, Some(Attention::WorkerGone)),
            (Blocked, Some(Activity::WaitingForUser), false, Some(Attention::Question)),
            (Done, None, true, None),
        ] {
            assert_eq!(seen(state, activity, asks), expected, "{state:?} {activity:?} {asks}");
        }
    }

    #[test]
    fn a_task_without_a_place_is_noticed_until_it_starts() {
        for (state, expected) in [
            (TaskState::Ready, Some(Attention::Repository)),
            (TaskState::Closed, None),
            (TaskState::Done, None),
        ] {
            assert_eq!(needs_attention(state, None, None, None, false, true), expected);
        }
    }

    #[test]
    fn a_task_that_waits_for_a_closed_one_is_noticed() {
        for (state, expected) in [(TaskState::Planned, Some(Attention::NeverReady)), (TaskState::Ready, None)]
        {
            assert_eq!(needs_attention(state, None, None, None, true, false), expected);
            assert_eq!(needs_attention(state, None, None, None, false, false), None);
        }
    }
}

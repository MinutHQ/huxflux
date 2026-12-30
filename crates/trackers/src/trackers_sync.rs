//! Which side follows the other when a task or its issue moves. Pure.

use huxflux_tasks::Progress;

/// Where the task and the issue are, and where both were when they last agreed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sides {
    pub(crate) task: Progress,
    pub(crate) issue: Progress,
    pub(crate) seen_task: Progress,
    pub(crate) seen_issue: Progress,
    pub(crate) has_worker: bool,
    /// The user lets the hub move issues.
    pub(crate) sends: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    /// Both are remembered as they are.
    Settle,
    MoveIssue,
    MoveTask,
}

/// Only a side that has moved can move the other. So nothing goes back and forth, whatever both call a state.
pub(crate) fn act(sides: Sides) -> Act {
    let Sides { task, issue, seen_task, seen_issue, has_worker, sends } = sides;
    if task == issue {
        Act::Settle
    } else if task != seen_task {
        if sends { Act::MoveIssue } else { Act::Settle }
    } else if issue != seen_issue && !has_worker {
        Act::MoveTask
    } else {
        Act::Settle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Progress; 4] = Progress::ALL;

    /// All that can happen, with a worker only on a task that is started.
    fn all() -> impl Iterator<Item = Sides> {
        let four = ALL.into_iter().flat_map(|task| {
            ALL.into_iter().flat_map(move |issue| {
                ALL.into_iter().flat_map(move |seen_task| {
                    ALL.into_iter().map(move |seen_issue| (task, issue, seen_task, seen_issue))
                })
            })
        });
        four.flat_map(|(task, issue, seen_task, seen_issue)| {
            [false, true].map(|sends| {
                let has_worker = task == Progress::Started;
                Sides { task, issue, seen_task, seen_issue, has_worker, sends }
            })
        })
    }

    /// What the tasks do with it: one without a worker can't be started.
    fn after(sides: Sides) -> Sides {
        let Sides { task, issue, .. } = sides;
        let (task, issue) = match act(sides) {
            Act::Settle => (task, issue),
            Act::MoveIssue => (task, task),
            Act::MoveTask if issue == Progress::Started => (Progress::Open, issue),
            Act::MoveTask => (issue, issue),
        };
        Sides { task, issue, seen_task: task, seen_issue: issue, ..sides }
    }

    #[test]
    fn one_step_is_always_enough() {
        for sides in all() {
            let settled = after(sides);
            assert_eq!(act(settled), Act::Settle, "{sides:?}");
            assert_eq!(after(settled), settled, "{sides:?}");
        }
    }

    #[test]
    fn nobody_moves_what_the_other_side_did_not_change() {
        for sides in all() {
            match act(sides) {
                Act::MoveIssue => assert!(sides.task != sides.seen_task && sides.sends, "{sides:?}"),
                Act::MoveTask => assert!(
                    sides.issue != sides.seen_issue && !sides.has_worker && sides.task == sides.seen_task,
                    "{sides:?}"
                ),
                Act::Settle => {}
            }
        }
    }

    #[test]
    fn the_usual_cases() {
        use Progress::{Closed, Done, Open, Started};
        for (task, seen_task, issue, seen_issue, expected) in [
            (Started, Open, Open, Open, Act::MoveIssue),
            (Done, Started, Started, Started, Act::MoveIssue),
            (Open, Open, Done, Open, Act::MoveTask),
            (Open, Open, Started, Open, Act::MoveTask),
            (Done, Done, Open, Done, Act::MoveTask),
            (Started, Started, Closed, Started, Act::Settle),
            // Both moved. The hub knows of real work.
            (Done, Started, Closed, Started, Act::MoveIssue),
        ] {
            let has_worker = task == Started;
            let sides = Sides { task, issue, seen_task, seen_issue, has_worker, sends: true };
            assert_eq!(act(sides), expected, "{sides:?}");
        }
    }
}

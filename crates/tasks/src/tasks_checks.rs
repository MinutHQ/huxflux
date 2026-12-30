//! What the results of gates mean for a task, and what its worker is told. Pure.

use huxflux_protocol::{CommandGate, GateResult, GatesDone, Unfit};
use serde::Serialize;
use utoipa::ToSchema;

use crate::tasks_model::{Gate, REVIEW};

/// After this many failures in a row, the task is blocked, or a worker could try forever.
const MAX_FAILURES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    /// The commands run, or wait for the machine.
    Running,
    /// All commands passed. The user has to look at the work.
    Review,
    Passed,
    Failed,
    /// The task moved on without it.
    Stopped,
}

impl CheckState {
    pub(crate) const ALL: [Self; 5] =
        [Self::Running, Self::Review, Self::Passed, Self::Failed, Self::Stopped];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Review => "review",
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }

    pub(crate) const fn is_open(self) -> bool {
        matches!(self, Self::Running | Self::Review)
    }
}

/// One time that all gates of a task were tried.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Check {
    pub round: u32,
    pub state: CheckState,
    /// Exactly this work was checked. Missing if it isn't known yet, or there is no version control.
    pub revision: Option<String>,
    /// Of the gates that have a result, also the user's review.
    pub results: Vec<GateResult>,
    /// Why the results don't count, or why there are none.
    pub problem: Option<String>,
    pub started_at_ms: i64,
}

pub(crate) fn commands(gates: &[Gate]) -> Vec<CommandGate> {
    let command = |gate: &Gate| match gate {
        Gate::Command(command) => Some(command.clone()),
        Gate::Review => None,
    };
    gates.iter().filter_map(command).collect()
}

/// Work that no gate looks at must not count as done, so then the user does.
fn needs_review(gates: &[Gate]) -> bool {
    gates.is_empty() || gates.contains(&Gate::Review)
}

/// What to do after the commands ran. The failure is for the worker.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Passed,
    Review,
    Failed(String),
}

pub(crate) fn judge(gates: &[Gate], done: &GatesDone) -> Verdict {
    if done.unfit == Some(Unfit::Unsaved) {
        return Verdict::Failed(
            "Your work was not checked, because some of it isn't saved in version control. Save or ignore all \
             files first."
                .into(),
        );
    }
    if let Some(failed) = done.results.iter().find(|result| !result.passed) {
        let how = match failed.exit {
            _ if failed.timed_out => "took too long".to_owned(),
            Some(exit) => format!("ended with {exit}"),
            None => "was ended from outside".into(),
        };
        return Verdict::Failed(format!("The check \"{}\" {how}:\n{}", failed.name, failed.output));
    }
    if done.unfit == Some(Unfit::Changed) {
        return Verdict::Failed(
            "Files changed while your work was checked, so the result doesn't count. Leave the folder alone \
             during a check, and ignore files that the checks make."
                .into(),
        );
    }
    let ran = |command: &CommandGate| done.results.iter().any(|result| result.name == command.name);
    if let Some(missing) = commands(gates).iter().find(|command| !ran(command)) {
        return Verdict::Failed(format!("The check \"{}\" did not run.", missing.name));
    }
    if needs_review(gates) { Verdict::Review } else { Verdict::Passed }
}

/// `states` are of all earlier checks, newest first.
pub(crate) fn has_failed_too_often(states: &[CheckState]) -> bool {
    let failures = states.iter().take_while(|state| **state == CheckState::Failed).count();
    failures > 0 && failures.is_multiple_of(MAX_FAILURES)
}

pub(crate) fn review(passed: bool, comment: Option<&str>) -> GateResult {
    let output = comment.unwrap_or_default().to_owned();
    GateResult { name: REVIEW.into(), passed, exit: None, timed_out: false, output }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str) -> Gate {
        Gate::Command(CommandGate { name: name.into(), command: "make".into(), seconds: 1 })
    }

    fn result(name: &str, exit: Option<i32>, timed_out: bool) -> GateResult {
        GateResult { name: name.into(), passed: exit == Some(0), exit, timed_out, output: "why".into() }
    }

    fn done(unfit: Option<Unfit>, results: Vec<GateResult>) -> GatesDone {
        GatesDone { revision: Some("r1".into()), unfit, results }
    }

    #[test]
    fn work_passes_only_if_everything_ran_and_passed_on_saved_work() {
        let gates = [command("a"), command("b")];
        let good = || vec![result("a", Some(0), false), result("b", Some(0), false)];
        assert_eq!(judge(&gates, &done(None, good())), Verdict::Passed);
        for (unfit, results, said) in [
            (Some(Unfit::Unsaved), vec![], "isn't saved"),
            (Some(Unfit::Changed), good(), "Files changed"),
            (None, vec![result("a", Some(2), false)], "\"a\" ended with 2:\nwhy"),
            (None, vec![result("a", None, true)], "\"a\" took too long"),
            (None, vec![result("a", None, false)], "\"a\" was ended"),
            (Some(Unfit::Changed), vec![result("a", Some(1), false)], "\"a\" ended with 1"),
            (None, vec![result("a", Some(0), false)], "\"b\" did not run"),
        ] {
            let Verdict::Failed(text) = judge(&gates, &done(unfit, results)) else { panic!("{said}") };
            assert!(text.contains(said), "{text}");
        }
    }

    #[test]
    fn the_user_looks_at_work_that_no_gate_covers() {
        let passed = done(None, vec![result("a", Some(0), false)]);
        assert_eq!(judge(&[], &done(None, vec![])), Verdict::Review);
        assert_eq!(judge(&[Gate::Review, command("a")], &passed), Verdict::Review);
        assert_eq!(judge(&[command("a")], &passed), Verdict::Passed);
    }

    #[test]
    fn a_worker_does_not_try_forever() {
        use CheckState::{Failed, Stopped};
        assert!(!has_failed_too_often(&[]) && !has_failed_too_often(&[Failed; 4]));
        assert!(has_failed_too_often(&[Failed; 5]) && has_failed_too_often(&[Failed; 10]));
        assert!(!has_failed_too_often(&[Failed; 6]), "the user let it go on");
        assert!(!has_failed_too_often(&[Failed, Stopped, Failed, Failed, Failed, Failed]));
    }
}

//! What has to happen so that sandboxes become what they should be. Pure.

use std::collections::BTreeMap;

use huxflux_kernel::SandboxId;
use huxflux_protocol::Limits;

use crate::{sandboxes_kind::Found, sandboxes_model::MINUTE};

/// After this many failures, the wait for the next try doesn't get longer.
const MOST_DOUBLINGS: u32 = 5;
/// How long a new runner gets to connect. After that, it is started once more.
const TO_CONNECT: i64 = 3 * MINUTE;

/// What has to happen with one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// `is_new` if its runner needs a new way in.
    Start {
        is_new: bool,
    },
    /// The one that runs was already told to stop, so another has to come.
    Restart,
    Stop,
}

/// How one is to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) limits: Limits,
    pub(crate) ends_at_ms: Option<i64>,
}

/// What this hub gave out since it started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Applied {
    pub(crate) run: Run,
    pub(crate) at_ms: i64,
}

/// `run` is missing for one that shouldn't run. `never_connected` if nothing was heard from its runner yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) run: Option<Run>,
    pub(crate) never_connected: bool,
    /// It was paused, and no new runner has come since.
    pub(crate) asleep: bool,
}

/// Compares what should be with what is.
pub(crate) fn steps(
    wanted: &BTreeMap<SandboxId, Wanted>,
    found: &[Found],
    applied: &BTreeMap<SandboxId, Applied>,
    now: i64,
) -> BTreeMap<SandboxId, Step> {
    let is_running = |id| found.iter().any(|one| one.id == id && one.is_running);
    let of_each = wanted.iter().filter_map(|(id, one)| {
        let applied = applied.get(id);
        let step = match (&one.run, is_running(*id)) {
            (Some(_), false) => Step::Start { is_new: true },
            (Some(_), true) if one.asleep && !one.never_connected => Step::Restart,
            (Some(run), true) => {
                // Without an earlier try, the hub stopped or failed before the runner was there.
                let is_early = applied.is_some_and(|applied| now - applied.at_ms <= TO_CONNECT);
                let is_late = one.never_connected && !is_early;
                if !is_late && applied.is_some_and(|applied| applied.run == *run) {
                    return None;
                }
                Step::Start { is_new: is_late }
            }
            (None, true) => Step::Stop,
            (None, false) => return None,
        };
        Some((*id, step))
    });
    of_each.collect()
}

/// Failed starts at a service that costs money. Each try waits longer than the one before.
#[derive(Default)]
pub(crate) struct Failed(BTreeMap<SandboxId, (u32, i64)>);

impl Failed {
    pub(crate) fn is_waiting(&self, id: SandboxId, now: i64) -> bool {
        self.0.get(&id).is_some_and(|(_, until)| now < *until)
    }

    pub(crate) fn add(&mut self, id: SandboxId, now: i64) {
        let (count, until) = self.0.entry(id).or_default();
        *until = now + ((MINUTE / 2) << (*count).min(MOST_DOUBLINGS));
        *count += 1;
    }

    pub(crate) fn clear(&mut self, id: SandboxId) {
        self.0.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::Network;

    use super::*;

    fn run(network: Network) -> Run {
        Run { limits: Limits { network, ..Limits::default() }, ends_at_ms: Some(9) }
    }

    #[test]
    fn what_is_becomes_what_should_be() {
        let id = SandboxId::generate();
        let (some, other) = (run(Network::Nothing), run(Network::Everything));
        let later = Run { ends_at_ms: Some(10), ..some.clone() };
        let running = |is_running| vec![Found { id, is_running, since_ms: Some(1) }];
        for (wanted, found, applied, expected) in [
            (Some(Some(&some)), vec![], None, Some(Step::Start { is_new: true })),
            (Some(Some(&some)), running(false), Some(&some), Some(Step::Start { is_new: true })),
            (Some(Some(&some)), running(true), Some(&some), None),
            // After a restart of the hub, a change of the profile, and another start by the user.
            (Some(Some(&some)), running(true), None, Some(Step::Start { is_new: false })),
            (Some(Some(&some)), running(true), Some(&other), Some(Step::Start { is_new: false })),
            (Some(Some(&later)), running(true), Some(&some), Some(Step::Start { is_new: false })),
            (Some(None), running(true), Some(&some), Some(Step::Stop)),
            (Some(None), running(false), None, None),
            // Such as one that was made after the copy that this hub was restored from.
            (None, running(true), None, None),
        ] {
            let wanted =
                wanted.map(|run| (id, Wanted { run: run.cloned(), never_connected: false, asleep: false }));
            let applied = applied.map(|run| (id, Applied { run: run.clone(), at_ms: 1 }));
            let steps = steps(&wanted.into_iter().collect(), &found, &applied.into_iter().collect(), 9);
            assert_eq!(steps, expected.map(|step| (id, step)).into_iter().collect());
        }
    }

    #[test]
    fn a_paused_one_that_still_runs_is_stopped_before_it_starts_again() {
        let id = SandboxId::generate();
        let after = |is_running, never_connected| {
            let wanted = Wanted { run: Some(run(Network::Nothing)), never_connected, asleep: true };
            let found = [Found { id, is_running, since_ms: Some(0) }];
            let applied = Applied { run: run(Network::Nothing), at_ms: 1 };
            steps(&[(id, wanted)].into(), &found, &[(id, applied)].into(), 2).remove(&id)
        };
        assert_eq!(after(true, false), Some(Step::Restart));
        assert_eq!(after(false, false), Some(Step::Start { is_new: true }));
        assert_eq!(after(true, true), None, "the new runner is on its way");
    }

    #[test]
    fn a_service_that_refuses_is_asked_less_and_less() {
        let (id, mut failed) = (SandboxId::generate(), Failed::default());
        assert!(!failed.is_waiting(id, 0));
        for wait in [30, 60, 120, 240, 480, 960, 960, 960] {
            failed.add(id, 5);
            assert!(
                failed.is_waiting(id, 4 + wait * 1000) && !failed.is_waiting(id, 5 + wait * 1000),
                "{wait}"
            );
        }
        failed.clear(id);
        assert!(!failed.is_waiting(id, 5));
    }

    #[test]
    fn a_runner_that_never_came_gets_a_second_try_but_not_at_once() {
        let id = SandboxId::generate();
        let after = |now, applied: Option<i64>, never_connected| {
            let some = run(Network::Nothing);
            let applied = applied.map(|at_ms| (id, Applied { run: some.clone(), at_ms }));
            let wanted = BTreeMap::from([(id, Wanted { run: Some(some), never_connected, asleep: false })]);
            let found = [Found { id, is_running: true, since_ms: Some(0) }];
            steps(&wanted, &found, &applied.into_iter().collect(), now).remove(&id)
        };
        let new = Some(Step::Start { is_new: true });
        assert_eq!(after(TO_CONNECT, Some(0), true), None, "it may still be on its way");
        assert_eq!(after(TO_CONNECT + 1, Some(0), true), new);
        assert_eq!(after(TO_CONNECT + 2, Some(TO_CONNECT + 1), true), None, "that was just now");
        assert_eq!(after(TO_CONNECT + 1, Some(0), false), None, "its agents go on without the hub");
        assert_eq!(after(1, None, true), new, "the hub stopped before it was complete");
    }
}

//! Random orders of everything that can happen, compared with a much simpler model of the rules.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a failed test should stop here"
)]

mod support;

use std::{collections::HashMap, fmt::Write as _};

use huxflux_kernel::{GrantId, RequestId};
use huxflux_policy::{
    Action, Answer, Author, Caller, Decision, Evidence, Level, Scope, answer_request, revoke_grant,
};
use support::{Hub, hub, in_project, lasting, once, said_to};

const ACTION: Action = Action::MergeMain;
const TARGETS: [&str; 2] = ["one", "two"];

/// What the user has allowed, kept separately from the code under test.
struct Expected {
    level: Level,
    /// Grants and whether they end after one use.
    grants: Vec<(GrantId, bool)>,
    questions: HashMap<&'static str, (RequestId, Option<Answer>)>,
}

impl Expected {
    fn check(&mut self, target: &'static str, decision: &Decision, trace: &str) {
        let answer = self.questions.get(target).and_then(|(_, answer)| *answer);
        let expected = match (self.level, answer) {
            (Level::Never, _) => Decision::Denied,
            (_, Some(Answer::Decline)) => Decision::Declined,
            (Level::Always, _) | (_, Some(Answer::Approve)) => Decision::Allowed,
            (Level::IfTold, None) if !self.grants.is_empty() => {
                if self.grants.iter().all(|(_, once)| *once) {
                    self.grants.remove(0);
                }
                Decision::Allowed
            }
            _ => {
                let Decision::WaitingForUser(id) = decision else { panic!("{decision:?} after {trace}") };
                let (known, _) = self.questions.entry(target).or_insert((*id, None));
                assert_eq!(known, id, "asked twice after {trace}");
                return;
            }
        };
        assert_eq!(*decision, expected, "after {trace}");
        self.questions.remove(target);
    }
}

async fn play(seed: u64) {
    let mut random = fastrand::Rng::with_seed(seed);
    let (hub, me): (Hub, _) = (hub(), in_project());
    let mut expected = Expected { level: Level::IfTold, grants: vec![], questions: HashMap::new() };
    let mut trace = format!("seed {seed}:");
    for _ in 0..40 {
        let target = TARGETS[random.usize(..TARGETS.len())];
        let step = random.u8(..10);
        write!(trace, " {step}/{target}").unwrap();
        match step {
            0..=3 => expected.check(target, &hub.attempt(me, ACTION, target).await, &trace),
            4 => {
                let level = Level::ALL[random.usize(..Level::ALL.len())];
                hub.set(Caller::User, Scope::Default, ACTION, level).await.unwrap();
                expected.level = level;
                if level != Level::IfTold {
                    expected.grants.clear();
                }
            }
            5 | 6 => {
                let terms = if random.bool() { once() } else { lasting() };
                let single = terms.once;
                let result = hub.grant(me, terms, said_to(me)).await;
                assert_eq!(result.is_ok(), expected.level == Level::IfTold, "after {trace}");
                expected.grants.extend(result.map(|grant| (grant.id, single)));
            }
            7 => {
                let forged = Evidence { author: Author::OutsideAgent, ..said_to(me) };
                hub.grant(me, lasting(), forged).await.unwrap_err();
                let raised = hub.set(Caller::Agent(me), Scope::Default, ACTION, Level::Always).await;
                raised.unwrap_err();
            }
            8 => {
                if let Some((id, _)) = expected.grants.pop() {
                    hub.write(move |tx| revoke_grant(tx, Caller::User, id)).await.unwrap();
                }
            }
            _ => {
                if let Some((id, answer @ None)) = expected.questions.get_mut(target) {
                    let (id, new) = (*id, if random.bool() { Answer::Approve } else { Answer::Decline });
                    hub.write(move |tx| answer_request(tx, Caller::User, id, new)).await.unwrap();
                    *answer = Some(new);
                }
            }
        }
    }
}

#[tokio::test]
async fn an_agent_gets_exactly_what_the_user_allowed() {
    for seed in 0..150 {
        play(seed).await;
    }
}

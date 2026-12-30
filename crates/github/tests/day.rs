//! A working day of 100 workers, in seconds.

use std::collections::BTreeMap;

use huxflux_kernel::AgentId;
use serde_json::json;

use crate::support::{
    pull::{check, open, said, with},
    server::SIZE,
    world::{MINUTE, Worker, World},
};

const WORKERS: u64 = 100;
const REPOSITORIES: u64 = 5;
/// The share of GitHub's limit that is ours, see "Asking the code host" in the plan.
const BUDGET: u32 = SIZE / 5;
/// Minutes until the last worker is done. Nothing happens in the rest of the day.
const BUSY: u64 = 290;

struct Job {
    worker: Worker,
    repository: String,
    number: u64,
    starts: u64,
}

impl Job {
    fn fails(&self) -> bool {
        self.number.is_multiple_of(3)
    }

    fn is_merged(&self) -> bool {
        !self.number.is_multiple_of(4)
    }

    /// What happens to it in this minute of its life.
    async fn live(&self, world: &mut World, minute: u64) {
        let Self { worker, repository, number, .. } = self;
        let (line, first) = (format!("line-{number}"), format!("{number}-first"));
        let with_checks = |result: &'static str| vec![check("lint", "SUCCESS"), check("test", result)];
        match minute {
            0 => world.publish(*worker, repository, &line, &first).await,
            1 => {
                let mut pull = open(*number, &line, &first);
                pull.checks = with_checks("");
                world.server.open(repository, pull);
            }
            5 => {
                let result = if self.fails() { "FAILURE" } else { "SUCCESS" };
                world.server.change(repository, *number, |pull| pull.checks = with_checks(result));
            }
            30 if self.fails() => {
                let second = format!("{number}-second");
                world.publish(*worker, repository, &line, &second).await;
                world.server.update(repository, *number, |pull| {
                    pull.commit = second;
                    pull.checks = with_checks("");
                });
            }
            34 if self.fails() => {
                world.server.change(repository, *number, |pull| pull.checks = with_checks("SUCCESS"));
            }
            90 => {
                let at = jiff::Timestamp::from_millisecond(world.now_ms()).unwrap();
                let review = json!({ "state": "CHANGES_REQUESTED", "submittedAt": at });
                let review = with(said(&format!("r{number}"), "ann", "MEMBER", at), &review);
                world.server.update(repository, *number, |pull| pull.reviews.push(review));
            }
            150 if self.is_merged() => {
                world.server.update(repository, *number, |pull| pull.state = "MERGED");
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_day_with_100_workers_stays_within_the_budget() {
    let mut world = World::new().await;
    let mut jobs = Vec::new();
    for number in 1..=WORKERS {
        let repository = format!("me/app-{}", number % REPOSITORIES);
        world.server.add_repository(&repository);
        // They start within two hours, several of them together.
        jobs.push(Job { worker: world.worker().await, repository, number, starts: number / 4 * 5 });
    }
    // Other people work in the same repositories.
    for repository in 0..REPOSITORIES {
        world.server.open(&format!("me/app-{repository}"), open(1000, "other", "other"));
    }

    let mut told: BTreeMap<AgentId, Vec<(u64, String)>> = BTreeMap::new();
    for minute in 0..BUSY {
        for job in &jobs {
            if let Some(age) = u64::checked_sub(minute, job.starts) {
                job.live(&mut world, age).await;
            }
        }
        if minute % 7 == 0 {
            world.server.update(&format!("me/app-{}", minute / 7 % REPOSITORIES), 1000, |_| {});
        }
        world.pass(MINUTE).await;
        for (agent, text) in world.told().await {
            told.entry(agent).or_default().push((minute, text));
        }
    }

    world.pass(MINUTE * u32::try_from(24 * 60 - BUSY).unwrap()).await;
    assert_eq!(world.told().await, []);

    let mut slowest = 0;
    for job in &jobs {
        assert_eq!(world.numbers(job.worker).await, [job.number]);
        let told = told.remove(&job.worker.agent).unwrap_or_default();
        let mut expected = vec![(job.starts + 90, "requested changes")];
        if job.fails() {
            expected.insert(0, (job.starts + 5, "\"CI / test\" failed"));
        }
        assert_eq!(told.len(), expected.len(), "{}: {told:?}", job.number);
        for ((at, text), (happened, what)) in told.iter().zip(expected) {
            assert!(text.contains(what) && text.contains(&format!("#{} ", job.number)), "{text}");
            slowest = slowest.max(at - happened);
        }
    }
    let (rest, graphql) = (world.server.used("rest"), world.server.used("graphql"));
    assert!(rest.0 <= BUDGET && graphql.0 <= BUDGET, "{rest:?}, {graphql:?}");
    assert_eq!(world.server.refused(), 0);
    assert!(slowest <= 10, "{slowest} minutes until an agent heard");
}

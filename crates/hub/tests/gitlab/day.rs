//! Half a working day of 20 workers on gitlab.com's free plan, in seconds.

use std::collections::BTreeMap;

use huxflux_hostkit::{MINUTE, Worker, World, check, pull, review};
use huxflux_kernel::AgentId;
use huxflux_pulls::{CheckState, PullState, ReviewState};

use super::{
    place,
    server::{Server, published_to},
};

const WORKERS: u64 = 20;
/// Requests in a minute and in an hour, by GitLab's documentation.
const SIZE: u32 = 100;
const SIZE_OF_HOUR: u32 = 5000;
const BUSY: u64 = 200;

struct Job {
    worker: Worker,
    repository: String,
    number: u64,
    starts: u64,
}

impl Job {
    /// What happens to it in this minute of its life.
    async fn live(&self, world: &mut World, server: &Server, minute: u64) {
        let Self { worker, repository, number, .. } = self;
        let (line, commit) = (format!("line-{number}"), format!("{number}-first"));
        let checks = |state| vec![check("lint", &commit, CheckState::Passed), check("test", &commit, state)];
        let now_ms = world.now_ms();
        match minute {
            0 => world.publish(*worker, repository, &line, &commit).await,
            1 => {
                let mut one = pull(repository, *number, &line, &commit, now_ms);
                one.checks = checks(CheckState::Pending);
                server.put(repository, one);
            }
            // Doesn't count as an update of the merge request.
            5 => {
                let mut one = server.get(repository, *number);
                one.checks = checks(CheckState::Failed);
                server.put(repository, one);
            }
            60 => server.update(repository, *number, |one| {
                one.reviews.push(review("ann", ReviewState::ChangesRequested, now_ms));
            }),
            90 => server.update(repository, *number, |one| {
                (one.summary.state, one.summary.closed_at_ms) = (PullState::Merged, Some(now_ms));
            }),
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_day_with_20_workers_fits_the_free_plan() {
    let place = place().await;
    let server = &place.server;
    server.limit(SIZE);
    let address = published_to(&server.address);
    let mut world = World::new(place.host.clone(), &address, server.clock.clone()).await;
    let mut jobs = Vec::new();
    for number in 1..=WORKERS {
        let repository = format!("me/app-{}", number % 3);
        if number <= 3 {
            server.add(&repository, None);
        }
        jobs.push(Job { worker: world.worker().await, repository, number, starts: number / 5 * 10 });
    }

    let mut told: BTreeMap<AgentId, Vec<(u64, String)>> = BTreeMap::new();
    for minute in 0..BUSY {
        for job in &jobs {
            if let Some(age) = u64::checked_sub(minute, job.starts) {
                job.live(&mut world, server, age).await;
            }
        }
        world.pass(MINUTE).await;
        for (agent, text) in world.told().await {
            told.entry(agent).or_default().push((minute, text));
        }
    }

    let mut slowest = 0;
    for job in &jobs {
        assert_eq!(world.numbers(job.worker).await, [job.number]);
        let told = told.remove(&job.worker.agent).unwrap_or_default();
        let expected = [(job.starts + 5, "\"test\" failed"), (job.starts + 60, "requested changes")];
        assert_eq!(told.len(), expected.len(), "{}: {told:?}", job.number);
        for ((at, text), (happened, what)) in told.iter().zip(expected) {
            assert!(text.contains(what), "{text}");
            slowest = slowest.max(at - happened);
        }
    }
    let (most, all, refused) = server.used();
    assert_eq!(refused, 0);
    // A fifth is ours, and the last question can go over it.
    assert!(most <= SIZE / 2 && all < SIZE_OF_HOUR / 2, "{most} in a minute, {all} in {BUSY} minutes");
    assert!(slowest <= 10, "{slowest} minutes until an agent heard");
}

use std::time::Duration;

use huxflux_agents::change_harness;
use huxflux_policy::Caller::User;
use huxflux_protocol::Outcome;
use huxflux_usage::{Recent, RecentUsage, recent_usage};

use crate::support::{World, thousand, usd};

async fn recent(world: &World) -> RecentUsage {
    let now = world.clock.now();
    world.hub.read(move |connection| recent_usage(connection, now)).await
}

/// Tokens and agents of the last 24 hours, 7 days and 30 days.
fn numbers(recent: &Recent) -> [(u64, u64); 3] {
    [&recent.last_24_hours, &recent.last_7_days, &recent.last_30_days]
        .map(|one| (one.sum.tokens.map_or(0, |tokens| tokens.total), one.agents))
}

async fn work(world: &mut World, harness: &str) {
    let agent = world.agent(harness, None).await;
    let turn = world.begin(agent).await;
    world.uses(turn, thousand()).await;
    world.end(turn, Outcome::Finished).await;
}

#[tokio::test]
async fn each_time_has_what_was_used_in_it_and_the_rest_is_forgotten() {
    let mut world = World::new().await;
    assert_eq!(recent(&world).await, RecentUsage::default());
    work(&mut world, "claude").await;
    assert_eq!(numbers(&recent(&world).await.all), [(1000, 1); 3]);

    let hours = |count| Duration::from_hours(count);
    for (later, expected) in [
        (hours(23), [(1000, 1); 3]),
        (hours(1), [(0, 0), (1000, 1), (1000, 1)]),
        (hours(6 * 24 - 1), [(0, 0), (1000, 1), (1000, 1)]),
        (hours(1), [(0, 0), (0, 0), (1000, 1)]),
        (hours(23 * 24 - 1), [(0, 0), (0, 0), (1000, 1)]),
    ] {
        world.clock.advance(later);
        let now = recent(&world).await;
        assert_eq!(numbers(&now.all), expected, "{later:?}");
        assert_eq!((now.harnesses.len(), now.accounts.len()), (1, 1));
    }
    world.clock.advance(hours(1));
    assert_eq!(recent(&world).await, RecentUsage::default());
}

#[tokio::test]
async fn harnesses_and_accounts_have_their_own_part_and_an_agent_counts_once_in_all() {
    let mut world = World::new().await;
    work(&mut world, "codex").await;
    let agent = world.agent("claude", None).await;
    for _ in 0..2 {
        let turn = world.begin(agent).await;
        world.uses(turn, thousand()).await;
        world.has_cost(turn, "s1", true, usd(5)).await;
        world.end(turn, Outcome::Finished).await;
    }
    world.hub.write(move |tx| change_harness(tx, User, agent, ("codex", None), [].into())).await.unwrap();
    let turn = world.begin(agent).await;
    world.end(turn, Outcome::Finished).await;

    let now = recent(&world).await;
    let harnesses: Vec<_> =
        now.harnesses.iter().map(|one| (one.harness.as_str(), numbers(&one.recent)[0])).collect();
    assert_eq!(harnesses, [("claude", (2000, 1)), ("codex", (1000, 2))]);
    let accounts: Vec<_> =
        now.accounts.iter().map(|one| (one.machine, one.harness.as_str(), numbers(&one.recent)[0])).collect();
    assert_eq!(accounts, [(world.machine, "claude", (2000, 1)), (world.machine, "codex", (1000, 2))]);
    let all = &now.all.last_30_days;
    assert_eq!(
        (all.agents, all.sum.turns, all.sum.turns_unknown, all.sum.costs.clone()),
        (2, 4, 1, vec![usd(5)])
    );
}

use huxflux_agents::change_harness;
use huxflux_kernel::Account;
use huxflux_machines::add_account;
use huxflux_policy::Caller::User;
use huxflux_protocol::{
    HARNESS_LIMITS, HARNESSES, HarnessLimits, KnownHarness, KnownHarnesses, LimitPool, Meter, Outcome,
};
use huxflux_usage::{AccountLimits, usage_limits};

use crate::support::{World, thousand};

fn pool(used_percent: f64, resets_at_ms: i64) -> LimitPool {
    let meter = Meter {
        id: "five_hour".into(),
        label: Some("5-hour limit".into()),
        used_percent: Some(used_percent),
        used: None,
        limit: None,
        remaining: None,
        unit: None,
        window: Some("PT5H".into()),
        resets_at_ms: Some(resets_at_ms),
        status: None,
    };
    let (label, description, url, state) = (Some("Plan usage".into()), None, None, None);
    LimitPool { id: "plan".into(), label, description, url, state, meters: vec![meter] }
}

async fn limits(world: &World) -> Vec<AccountLimits> {
    let now = world.clock.now();
    world.hub.read(move |connection| usage_limits(connection, now)).await
}

#[tokio::test]
async fn each_account_has_the_newest_limits_that_its_harness_reported() {
    let mut world = World::new().await;
    let now_ms = world.clock.now().as_millisecond();
    let say =
        |harness: &str, pools| HarnessLimits { account: Account::First, harness: harness.into(), pools };
    let later = now_ms + 60_000;
    for content in [
        say("codex", vec![pool(1.0, later)]),
        say("claude", vec![pool(10.0, later), pool(20.0, later)]),
        say("claude", vec![pool(30.0, later)]),
        say("claude", vec![pool(30.0, later)]),
    ] {
        world.runner.say(HARNESS_LIMITS, &content).await;
    }
    let known: Vec<_> = limits(&world).await.into_iter().map(|one| (one.harness, one.pools)).collect();
    assert_eq!(known, [("claude".into(), vec![pool(30.0, later)]), ("codex".into(), vec![pool(1.0, later)])]);
    let events = world.hub.events_about(&format!("machine:{}", world.machine)).await;
    let changes = events.iter().filter(|kind| *kind == "usage.limits_changed").count();
    assert_eq!(changes, 3, "the same again is no news");

    world.clock.advance(std::time::Duration::from_secs(60));
    let meter = &limits(&world).await[0].pools[0].meters[0];
    assert_eq!((meter.used_percent, meter.resets_at_ms), (None, None), "it has reset");
}

#[tokio::test]
async fn an_account_that_holds_up_an_agent_is_listed_even_if_its_harness_reports_nothing() {
    let mut world = World::new().await;
    let agent = world.agent("gemini", None).await;
    let turn = world.begin(agent).await;
    let resets_at_ms = Some(world.clock.now().as_millisecond() + 1000);
    world.end(turn, Outcome::UsageLimit { message: "Full.".into(), resets_at_ms }).await;
    let [account] = &limits(&world).await[..] else { panic!("one account") };
    assert_eq!((account.machine, account.harness.as_str()), (world.machine, "gemini"));
    assert_eq!((account.reached, account.reached_until_ms), (true, resets_at_ms));
    assert_eq!((account.pools.len(), account.reported_at_ms), (0, None));

    world.clock.advance(std::time::Duration::from_secs(1));
    assert_eq!(limits(&world).await, []);
}

#[tokio::test]
async fn sums_are_per_account() {
    let mut world = World::new().await;
    for harness in ["claude", "codex", "claude"] {
        let agent = world.agent(harness, None).await;
        let turn = world.begin(agent).await;
        world.uses(turn, thousand()).await;
    }
    let period = world.period(1, "UTC").await;
    let total = |sum: &huxflux_usage::HarnessSum| (sum.harness.clone(), sum.sum.tokens.unwrap().total);
    let expected = [("claude".into(), 2000), ("codex".into(), 1000)];
    assert_eq!(period.harnesses.iter().map(total).collect::<Vec<_>>(), expected);
    assert_eq!(period.days[0].harnesses.iter().map(total).collect::<Vec<_>>(), expected);
    assert!(period.harnesses.iter().all(|sum| sum.machine == world.machine));
}

/// Another login for the same harness on the same machine.
async fn another(world: &mut World) -> Account {
    let known = KnownHarness {
        name: "claude".into(),
        title: "Claude".into(),
        installed: true,
        install: None,
        sign_in: None,
        accounts: true,
    };
    world.runner.say(HARNESSES, &KnownHarnesses { harnesses: vec![known] }).await;
    let machine = world.machine;
    let added = world.hub.write(move |tx| add_account(tx, User, machine, "claude", "Work")).await;
    Account::Added(added.unwrap())
}

#[tokio::test]
async fn two_logins_of_one_harness_are_counted_apart() {
    let mut world = World::new().await;
    let work = another(&mut world).await;
    let later = world.clock.now().as_millisecond() + 60_000;
    for (account, percent, times) in [(Account::First, 10.0, 1), (work, 20.0, 2)] {
        let content = HarnessLimits { harness: "claude".into(), account, pools: vec![pool(percent, later)] };
        world.runner.say(HARNESS_LIMITS, &content).await;
        for _ in 0..times {
            let agent = world.agent_with(("claude", Some(account)), None).await;
            let turn = world.begin(agent).await;
            world.uses(turn, thousand()).await;
            world.has_cost(turn, &agent.to_string(), true, crate::support::usd(5)).await;
            world.end(turn, Outcome::Finished).await;
        }
    }
    let known: Vec<_> = limits(&world).await.into_iter().map(|one| (one.account, one.pools)).collect();
    assert_eq!(known, [(Account::First, vec![pool(10.0, later)]), (work, vec![pool(20.0, later)])]);
    let sums = world.period(1, "UTC").await.harnesses;
    let used = |sum: &huxflux_usage::HarnessSum| {
        (sum.account, sum.sum.turns, sum.sum.tokens.unwrap().total, sum.sum.costs[0].micros)
    };
    let mut used: Vec<_> = sums.iter().map(used).collect();
    used.sort_by_key(|sum| sum.1);
    assert_eq!(used, [(Account::First, 1, 1000, 5), (work, 2, 2000, 10)]);

    // Only the one that reached its limit is held up.
    let agent = world.agent_with(("claude", Some(work)), None).await;
    let turn = world.begin(agent).await;
    world.end(turn, Outcome::UsageLimit { message: "Full.".into(), resets_at_ms: Some(later) }).await;
    let reached: Vec<_> = limits(&world).await.into_iter().map(|one| (one.account, one.reached)).collect();
    assert_eq!(reached, [(Account::First, false), (work, true)]);
}

#[tokio::test]
async fn an_agent_that_changes_its_account_within_an_hour_counts_for_both() {
    let mut world = World::new().await;
    let work = another(&mut world).await;
    let agent = world.agent("claude", None).await;
    let first = world.begin(agent).await;
    world.end(first, Outcome::Finished).await;
    let change = move |tx: &mut huxflux_store::Tx<'_>| {
        change_harness(tx, User, agent, ("claude", Some(work)), [].into())
    };
    world.hub.write(change).await.unwrap();
    let second = world.begin(agent).await;
    world.uses(second, thousand()).await;
    world.end(second, Outcome::Finished).await;
    let sums = world.period(1, "UTC").await.harnesses;
    let counted: Vec<_> =
        sums.iter().map(|sum| (sum.account, sum.sum.turns, sum.sum.turns_unknown)).collect();
    assert_eq!(counted, [(Account::First, 1, 1), (work, 1, 0)]);
}

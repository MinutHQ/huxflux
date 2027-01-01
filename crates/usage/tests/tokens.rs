use std::time::Duration;

use huxflux_kernel::{ProjectId, TurnId};
use huxflux_protocol::{Failure, Outcome, TURN_CONTEXT, TokenUse, TurnContext};
use huxflux_usage::{Sum, TurnUsage, of_agent, of_project, of_turns};

use crate::support::{World, thousand};

fn counted(tokens: TokenUse, turns: u64) -> Sum {
    Sum { tokens: Some(tokens), costs: vec![], turns, turns_unknown: 0 }
}

fn times(count: u64) -> TokenUse {
    let part = |part: Option<u64>| part.map(|part| part * count);
    let one = thousand();
    TokenUse {
        total: one.total * count,
        input: part(one.input),
        cache_read: part(one.cache_read),
        cache_written: part(one.cache_written),
        output: part(one.output),
    }
}

#[tokio::test]
async fn every_call_to_a_model_counts_for_its_turn_and_in_the_sums() {
    let mut world = World::new().await;
    let agent = world.agent("claude", None).await;
    let first = world.begin(agent).await;
    world.uses(first, thousand()).await;
    world.uses(first, thousand()).await;
    world.end(first, Outcome::Finished).await;
    let second = world.begin(agent).await;
    world.uses(second, thousand()).await;

    let turn = |turn, count| TurnUsage {
        turn,
        harness: "claude".into(),
        account: huxflux_kernel::Account::First,
        tokens: Some(times(count)),
        cost: None,
    };
    assert_eq!(world.turns(agent).await, [turn(second, 1), turn(first, 2)]);
    assert_eq!(world.sum(agent).await, counted(times(3), 2));
    let older = world.hub.read(move |connection| of_turns(connection, agent, Some(second), 10)).await;
    assert_eq!(older, [turn(first, 2)]);
}

#[tokio::test]
async fn a_turn_keeps_its_numbers_however_it_ends_and_after_it_too() {
    for outcome in [
        Outcome::Stopped,
        Outcome::Failed(Failure { code: "harness_failed".into(), message: "No.".into() }),
        Outcome::UsageLimit { message: "Full.".into(), resets_at_ms: None },
    ] {
        let mut world = World::new().await;
        let agent = world.agent("claude", None).await;
        let turn = world.begin(agent).await;
        world.uses(turn, thousand()).await;
        world.end(turn, outcome.clone()).await;
        assert_eq!(world.sum(agent).await, counted(times(1), 1), "{outcome:?}");
        // From a helper that was still busy.
        world.uses(turn, thousand()).await;
        assert_eq!(world.sum(agent).await, counted(times(2), 1), "{outcome:?}");
    }
}

#[tokio::test]
async fn the_same_event_sent_again_after_a_lost_connection_counts_once() {
    let mut world = World::new().await;
    let agent = world.agent("claude", None).await;
    let turn = world.begin(agent).await;
    world.uses(turn, thousand()).await;
    world.runner.reconnect(&world.hub).await;
    assert_eq!(world.sum(agent).await, counted(times(1), 1));
}

#[tokio::test]
async fn what_a_harness_does_not_say_is_unknown_and_not_zero() {
    let mut world = World::new().await;
    let agent = world.agent("pi", None).await;
    let turn = world.begin(agent).await;
    world.end(turn, Outcome::Finished).await;
    let nothing = Sum { tokens: None, costs: vec![], turns: 1, turns_unknown: 1 };
    assert_eq!(world.sum(agent).await, nothing);
    assert_eq!(world.turns(agent).await[0].tokens, None);

    let turn = world.begin(agent).await;
    world.uses(turn, TokenUse::of(10, None)).await;
    let known = Some(TokenUse::of(10, None));
    assert_eq!(world.sum(agent).await, Sum { tokens: known, costs: vec![], turns: 2, turns_unknown: 1 });
}

#[tokio::test]
async fn a_project_has_the_sum_of_everyone_while_they_were_in_it() {
    let mut world = World::new().await;
    let project = ProjectId::generate();
    let leader = world.agent("claude", Some(project)).await;
    let worker = world.agent("codex", Some(project)).await;
    let other = world.agent("codex", None).await;
    for (agent, count) in [(leader, 1), (worker, 2), (other, 1)] {
        let turn = world.begin(agent).await;
        for _ in 0..count {
            world.uses(turn, thousand()).await;
        }
        world.end(turn, Outcome::Finished).await;
    }
    world.join(worker, None).await;
    let turn = world.begin(worker).await;
    world.uses(turn, thousand()).await;

    let usage = world.hub.read(move |connection| of_project(connection, project)).await;
    assert_eq!(usage.all, counted(times(3), 2));
    let mut parts: Vec<_> = usage.agents.into_iter().map(|part| (part.agent, part.sum)).collect();
    parts.sort_by_key(|part| part.1.tokens.map(|tokens| tokens.total));
    assert_eq!(parts, [(leader, counted(times(1), 1)), (worker, counted(times(2), 1))]);
    assert_eq!(world.sum(worker).await, counted(times(3), 2), "of the worker, everything");
}

#[tokio::test]
async fn days_have_what_was_used_on_them_and_a_turn_counts_where_it_began() {
    let mut world = World::new().await;
    let agent = world.agent("claude", None).await;
    let turn = world.begin(agent).await;
    world.clock.advance(Duration::from_hours(11));
    world.uses(turn, thousand()).await;

    let period = world.period(2, "UTC").await;
    assert_eq!(period.days.len(), 1);
    assert_eq!((period.days[0].date.as_str(), &period.days[0].harnesses[0].sum), ("2026-12-30", &period.all));
    assert_eq!(period.all, counted(times(1), 1));

    // It is already the next day there. The turn is still from the day before.
    let period = world.period(2, "Europe/Stockholm").await;
    let days: Vec<_> =
        period.days.iter().map(|day| (day.date.as_str(), day.harnesses[0].sum.clone())).collect();
    let begun = Sum { turns: 1, ..Sum::default() };
    assert_eq!(days, [("2026-12-30", begun), ("2026-12-31", counted(times(1), 0))]);
    assert_eq!(world.period(1, "Europe/Stockholm").await.all, counted(times(1), 0));
}

#[tokio::test]
async fn another_machine_can_not_add_to_a_turn() {
    let mut world = World::new().await;
    let agent = world.agent("claude", None).await;
    let turn = world.begin(agent).await;
    let stranger = world.hub.pair().await;
    let own = std::mem::replace(&mut world.runner, world.hub.connect(stranger).await);
    world.uses(turn, thousand()).await;
    world.uses(TurnId::generate(), thousand()).await;
    assert_eq!(world.sum(agent).await.tokens, None);
    drop(own);
}

#[tokio::test]
async fn the_memory_is_as_full_as_the_harness_said_last() {
    let mut world = World::new().await;
    let agent = world.agent("claude", None).await;
    let turn = world.begin(agent).await;
    let full = async |world: &World| {
        let usage = world.hub.read(move |connection| of_agent(connection, agent)).await;
        usage.context.map(|context| (context.tokens, context.size))
    };
    assert_eq!(full(&world).await, None);
    for (tokens, size) in [(500, Some(1000)), (200, None)] {
        world.runner.say(TURN_CONTEXT, &TurnContext { turn, tokens, size }).await;
        assert_eq!(full(&world).await, Some((tokens, size)));
    }
}

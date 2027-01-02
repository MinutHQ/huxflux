use huxflux_protocol::{Cost, Outcome};
use huxflux_usage::Sum;

use crate::support::{World, usd};

fn cost(sum: &Sum) -> Vec<(&str, u64)> {
    sum.costs.iter().map(|cost| (cost.currency.as_str(), cost.micros)).collect()
}

#[tokio::test]
async fn the_sum_of_a_conversation_is_split_over_its_turns() {
    let mut world = World::new().await;
    let agent = world.agent("claude", None).await;
    let mut turns = Vec::new();
    // The third is from a new program that goes on with the same conversation.
    for (sum, from_start) in [(100, true), (150, true), (400, false)] {
        let turn = world.begin(agent).await;
        world.has_cost(turn, "s1", from_start, usd(sum)).await;
        world.end(turn, Outcome::Stopped).await;
        turns.push(turn);
    }
    let each: Vec<_> = world.turns(agent).await.into_iter().map(|turn| turn.cost).collect();
    assert_eq!(each, [Some(usd(250)), Some(usd(50)), Some(usd(100))]);
    assert_eq!(cost(&world.sum(agent).await), [("USD", 400)]);
    assert_eq!(world.period(1, "UTC").await.all.costs, [usd(400)]);
}

#[tokio::test]
async fn costs_from_before_that_nobody_noted_are_unknown() {
    let mut world = World::new().await;
    let agent = world.agent("pi", None).await;
    let turn = world.begin(agent).await;
    world.has_cost(turn, "old", false, usd(9_000_000)).await;
    assert_eq!(world.sum(agent).await.costs, []);
    assert_eq!(world.turns(agent).await[0].cost, None);
    world.end(turn, Outcome::Finished).await;
    let turn = world.begin(agent).await;
    world.has_cost(turn, "old", false, usd(9_000_005)).await;
    assert_eq!(cost(&world.sum(agent).await), [("USD", 5)]);
}

#[tokio::test]
async fn conversations_and_currencies_are_counted_apart() {
    let mut world = World::new().await;
    let agent = world.agent("claude", None).await;
    let turn = world.begin(agent).await;
    world.has_cost(turn, "s1", true, usd(100)).await;
    world.has_cost(turn, "s2", true, usd(30)).await;
    world.has_cost(turn, "s3", true, Cost { currency: "credits".into(), micros: 7 }).await;
    assert_eq!(cost(&world.sum(agent).await), [("USD", 130), ("credits", 7)]);
    assert_eq!(world.turns(agent).await[0].cost, Some(usd(130)), "a turn has its first currency");
}

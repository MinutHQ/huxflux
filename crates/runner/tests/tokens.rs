use huxflux_agents::{Activity, Tokens, agent, set_settings};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_usage::{AgentUsage, of_agent, of_turns, usage_limits};
use jiff::Timestamp;
use serde_json::json;
use tokio::time::{sleep, timeout};

use crate::support::{Machine, SOON};

async fn usage(machine: &Machine, id: AgentId) -> AgentUsage {
    machine.hub.read(move |connection| of_agent(connection, id)).await
}

/// The oldest turn first: its tokens, and its cost in millionths.
async fn turns(machine: &Machine, id: AgentId) -> Vec<(Option<u64>, Option<u64>)> {
    let mut turns = machine.hub.read(move |connection| of_turns(connection, id, None, 10)).await;
    turns.reverse();
    let numbers = |turn: huxflux_usage::TurnUsage| {
        (turn.tokens.map(|tokens| tokens.total), turn.cost.map(|cost| cost.micros))
    };
    turns.into_iter().map(numbers).collect()
}

async fn finish(machine: &Machine, id: AgentId, script: &str) {
    machine.say(id, script).await;
    machine.outcome(id).await;
}

#[tokio::test]
async fn the_hub_knows_how_many_tokens_an_agent_has_used() {
    let machine = Machine::start("", |_| {}).await;
    let id = machine.agent().await;
    let used = r#"update {"sessionUpdate":"token_usage","usage":{"totalTokens":100,"cachedReadTokens":70}}"#;
    machine.say(id, &format!("{used}\n{used}\nsay done")).await;
    machine.until_activity(id, Activity::Idle).await;
    let tokens = machine.hub.read(move |connection| agent(connection, id)).await.tokens;
    assert_eq!(tokens, Tokens { new: 60, cached: 140 }, "reading from the cache costs little");
}

#[tokio::test]
async fn a_turn_that_is_stopped_or_fails_keeps_its_tokens() {
    let machine = Machine::start("", |_| {}).await;
    let id = machine.agent().await;
    for script in ["tokens 100\nend cancelled", "tokens 200\nfail no", "tokens 300\ncrash"] {
        finish(&machine, id, script).await;
    }
    assert_eq!(turns(&machine, id).await, [(Some(100), None), (Some(200), None), (Some(300), None)]);
}

#[tokio::test]
async fn tokens_after_a_turn_count_for_it_and_not_for_the_next() {
    let machine = Machine::start("", |_| {}).await;
    let id = machine.agent().await;
    finish(&machine, id, "tokens 100\nlate 50").await;
    finish(&machine, id, "tokens 200").await;
    assert_eq!(turns(&machine, id).await, [(Some(150), None), (Some(200), None)]);
}

#[tokio::test]
async fn tokens_while_settings_change_count_for_the_turn_before() {
    let machine = Machine::start("busy-between", |_| {}).await;
    let id = machine.agent().await;
    finish(&machine, id, "tokens 100").await;
    let change = serde_json::from_value(json!({ "mode": "edit" })).unwrap();
    machine.hub.write(move |tx| set_settings(tx, Caller::User, id, change)).await.unwrap();
    finish(&machine, id, "tokens 200").await;
    assert_eq!(turns(&machine, id).await, [(Some(150), None), (Some(200), None)]);
}

#[tokio::test]
async fn nothing_is_counted_twice_or_lost_when_the_runner_starts_again() {
    let mut machine = Machine::start("no-resume,load", |_| {}).await;
    let id = machine.agent().await;
    finish(&machine, id, "tokens 100\nused 100 1000 0.5").await;
    machine.restart().await;
    // Loading the conversation repeats what it used before.
    finish(&machine, id, "tokens 200\nused 300 1000 0.75").await;
    assert_eq!(turns(&machine, id).await, [(Some(100), Some(500_000)), (Some(200), Some(250_000))]);
    let usage = usage(&machine, id).await;
    assert_eq!(usage.sum.costs[0].micros, 750_000);
    assert_eq!(usage.context.map(|now| (now.tokens, now.size)), Some((300, Some(1000))));
}

#[tokio::test]
async fn limits_reach_the_hub_for_the_harness_that_reported_them() {
    let machine = Machine::start("", |_| {}).await;
    let id = machine.agent().await;
    finish(&machine, id, "quota 10\nquota 40").await;
    let waiting = async {
        loop {
            let limits = machine.hub.read(|connection| usage_limits(connection, Timestamp::now())).await;
            if let [account] = &limits[..]
                && account.pools[0].meters[0].used_percent == Some(40.0)
            {
                return (account.machine, account.harness.clone());
            }
            sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    assert_eq!(timeout(SOON, waiting).await.unwrap(), (machine.id, "fake".into()));
}

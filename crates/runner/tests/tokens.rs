use crate::support::Machine;
use huxflux_agents::{Activity, Tokens, agent};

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

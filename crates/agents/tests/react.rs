use huxflux_agents::{NewReaction, ReactedBy, Reaction, react, set_reactions, transcript};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_testkit::Hub;

use crate::support::{as_agent, hub, load, ready_agent, reply, talk};

async fn put(hub: &Hub, agent: AgentId, emoji: &str, words: Option<&str>) -> Result<(), &'static str> {
    let new = NewReaction { emoji: emoji.into(), words: words.map(Into::into), remove: false };
    hub.write(move |tx| react(tx, as_agent(agent), &new)).await.map_err(|error| error.code())
}

async fn reactions(hub: &Hub, agent: AgentId, text: &str) -> Vec<Reaction> {
    let all = hub.read(move |connection| transcript(connection, agent, None, 100)).await;
    all.into_iter()
        .find(|entry| entry.content.get("text").is_some_and(|found| found == text))
        .unwrap()
        .reactions
}

#[tokio::test]
async fn an_agent_reacts_to_the_newest_message_or_to_one_with_some_words() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "The first idea").await;
    talk(&hub, &mut runner, agent, "The second idea").await;
    let unread = load(&hub, agent).await.reading;
    put(&hub, agent, "👀", None).await.unwrap();
    put(&hub, agent, "👍", Some(" first ")).await.unwrap();
    let on = reactions(&hub, agent, "The second idea").await;
    assert_eq!((on.len(), on[0].emoji.as_str(), on[0].by), (1, "👀", ReactedBy::Agent));
    assert_eq!(reactions(&hub, agent, "The first idea").await[0].emoji, "👍");
    assert_eq!(load(&hub, agent).await.reading, unread, "it is no news");
}

#[tokio::test]
async fn it_takes_away_only_its_own() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (sent, _) = talk(&hub, &mut runner, agent, "Hi").await;
    put(&hub, agent, "👍", None).await.unwrap();
    let both = ["👍".to_owned()];
    hub.write(move |tx| set_reactions(tx, Caller::User, agent, sent, &both)).await.unwrap();
    assert_eq!(reactions(&hub, agent, "Hi").await.len(), 2);
    let away = NewReaction { emoji: "👍".into(), words: None, remove: true };
    hub.write(move |tx| react(tx, as_agent(agent), &away)).await.unwrap();
    let left: Vec<_> = reactions(&hub, agent, "Hi").await.into_iter().map(|one| one.by).collect();
    assert_eq!(left, [ReactedBy::User]);
}

#[tokio::test]
async fn it_reacts_only_to_messages_that_it_got() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    assert_eq!(put(&hub, agent, "👍", None).await, Err("message_not_found"));
    reply(&hub, &mut runner, agent, "My own words").await;
    assert_eq!(put(&hub, agent, "👍", Some("own words")).await, Err("message_not_found"));
    assert_eq!(put(&hub, agent, "okay", None).await, Err("not_an_emoji"));
    let new = NewReaction { emoji: "👍".into(), ..NewReaction::default() };
    let by_user = hub.write(move |tx| react(tx, Caller::User, &new)).await;
    assert_eq!(by_user.map_err(|error| error.code()), Err("agents_only"));
}

use huxflux_agents::{Entry, NewCopy, ReactedBy, copy_agent, set_reactions, transcript};
use huxflux_kernel::{AgentId, EntryId};
use huxflux_policy::Caller;
use huxflux_protocol::{Outcome, TurnStarted};
use huxflux_testkit::Hub;

use crate::support::{as_agent, end, hub, load, next_start, ready_agent, reply, say, working_agent};

async fn react(hub: &Hub, agent: AgentId, entry: EntryId, emoji: &[&str]) -> Result<(), &'static str> {
    let emoji: Vec<String> = emoji.iter().map(|one| (*one).to_owned()).collect();
    hub.write(move |tx| set_reactions(tx, Caller::User, agent, entry, &emoji))
        .await
        .map_err(|error| error.code())
}

async fn find(hub: &Hub, agent: AgentId, text: &str) -> Entry {
    let all = hub.read(move |connection| transcript(connection, agent, None, 100)).await;
    all.into_iter().find(|entry| entry.content.get("text").is_some_and(|found| found == text)).unwrap()
}

fn emoji(entry: &Entry) -> Vec<&str> {
    assert!(entry.reactions.iter().all(|one| one.by == ReactedBy::User && one.at_ms > 0));
    entry.reactions.iter().map(|one| one.emoji.as_str()).collect()
}

#[tokio::test]
async fn the_user_puts_emoji_on_an_entry_and_takes_them_away() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "Done").await;
    react(&hub, agent, said, &["👍", "🎉", "👍"]).await.unwrap();
    assert_eq!(emoji(&find(&hub, agent, "Done").await), ["👍", "🎉"]);
    react(&hub, agent, said, &["👍", "🎉"]).await.unwrap();
    react(&hub, agent, said, &["🎉"]).await.unwrap();
    assert_eq!(emoji(&find(&hub, agent, "Done").await), ["🎉"]);
    let events = hub.events_about(&format!("agent:{agent}")).await;
    let changes = events.iter().filter(|kind| *kind == "entry.reactions").count();
    assert_eq!(changes, 2, "the same again is no news");
}

#[tokio::test]
async fn the_agent_hears_of_it_once_with_the_next_message_of_the_user() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "Shall I go on?\nIt takes an hour.").await;
    react(&hub, agent, said, &["👍", "🎉"]).await.unwrap();
    assert_eq!(load(&hub, agent).await.waiting_messages, 0, "nothing starts because of it");
    say(&hub, agent, "Hi").await;
    let (command, start) = next_start(&mut runner).await;
    let expected =
        "[The user reacted with 👍 🎉 to what you said]\n> Shall I go on?\n> It takes an hour.\n\nHi";
    assert_eq!(start.message.text, expected);
    runner.done(command, &TurnStarted { session: Some("one".into()) }).await;
    end(&mut runner, start.turn, Outcome::Finished).await;
    say(&hub, agent, "More").await;
    assert_eq!(next_start(&mut runner).await.1.message.text, "More");
}

#[tokio::test]
async fn what_came_with_a_lost_message_comes_with_the_next() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "Done").await;
    react(&hub, agent, said, &["👍"]).await.unwrap();
    say(&hub, agent, "one").await;
    let (command, _) = next_start(&mut runner).await;
    runner.fail(command, "broken").await;
    say(&hub, agent, "two").await;
    let (_, start) = next_start(&mut runner).await;
    assert_eq!(start.message.text, "[The user reacted with 👍 to what you said]\n> Done\n\ntwo");
}

#[tokio::test]
async fn one_that_was_taken_away_is_never_told() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "Done").await;
    react(&hub, agent, said, &["👍"]).await.unwrap();
    react(&hub, agent, said, &[]).await.unwrap();
    say(&hub, agent, "Hi").await;
    assert_eq!(next_start(&mut runner).await.1.message.text, "Hi");
}

#[tokio::test]
async fn a_copy_has_them_too() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "Done").await;
    react(&hub, agent, said, &["👍"]).await.unwrap();
    let new = NewCopy { before: None, after: None, files: false, name: None };
    let copy = hub.write(move |tx| copy_agent(tx, Caller::User, agent, new)).await.unwrap();
    assert_eq!(emoji(&find(&hub, copy, "Done").await), ["👍"]);
}

#[tokio::test]
async fn only_the_user_puts_one_emoji_after_the_other_on_what_is_there() {
    let hub = hub();
    let (agent, _runner, _) = working_agent(&hub).await;
    let entry = find(&hub, agent, "first").await.id;
    assert_eq!(react(&hub, agent, EntryId::generate(), &["👍"]).await, Err("entry_not_found"));
    assert_eq!(react(&hub, AgentId::generate(), entry, &["👍"]).await, Err("agent_not_found"));
    assert_eq!(react(&hub, agent, entry, &["yes"]).await, Err("not_an_emoji"));
    assert_eq!(react(&hub, agent, entry, &["👍"; 11]).await, Err("too_many_reactions"));
    let by_agent = hub.write(move |tx| set_reactions(tx, as_agent(agent), agent, entry, &[])).await;
    assert_eq!(by_agent.map_err(|error| error.code()), Err("user_only"));
}

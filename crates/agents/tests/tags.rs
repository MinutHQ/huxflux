use crate::support::{
    a_bot, bot_chat, bot_rights, end, hub, load, next_start, prepare, ready_agent, reply, say, talk, tell,
};
use huxflux_access::{mute_connection, remove_connection};
use huxflux_agents::{
    Delivery, Entry, MessageState, NewMessage, held_talks, open_mentions, transcript, user_message,
    waiting_for_bots, waiting_messages, words_for_bot, work_finished,
};
use huxflux_kernel::{AgentId, ConnectionId};
use huxflux_policy::Caller;
use huxflux_protocol::{Outcome, Tag, TurnStarted};
use huxflux_testkit::Hub;
use serde_json::json;

const WORKER: Tag = Tag::Worker {};
const USER: Tag = Tag::User {};

const fn to(bot: ConnectionId) -> Tag {
    Tag::Bot { bot }
}

async fn newest(hub: &Hub, agent: AgentId) -> Entry {
    hub.read(move |connection| transcript(connection, agent, None, 1)).await.remove(0)
}

async fn needs_user(hub: &Hub) -> usize {
    hub.read(open_mentions).await.len()
}

async fn bots_wait(hub: &Hub) -> usize {
    hub.read(waiting_for_bots).await.len()
}

#[tokio::test]
async fn the_worker_is_not_told_about_a_message_for_a_bot() {
    let hub = hub();
    let (agent, _runner, bot) = bot_chat(&hub).await;
    let id = tell(&hub, Caller::User, agent, "secret plan", vec![to(bot)]).await.unwrap();
    let entry = newest(&hub, agent).await;
    assert_eq!(entry.content["text"], "secret plan");
    assert_eq!(entry.content["tags"], json!([{ "kind": "bot", "bot": bot }]));
    let waiting = hub.read(waiting_for_bots).await;
    assert_eq!((waiting[0].entry, waiting[0].bot, waiting.len()), (id, bot, 1));
    let words = hub.read(move |connection| words_for_bot(connection, id)).await;
    assert_eq!(words, "secret plan", "and nothing else of the chat");
    assert_eq!(load(&hub, agent).await.waiting_messages, 0);
    let proof = hub.read(move |connection| user_message(connection, agent, "secret plan")).await;
    assert_eq!(proof, None, "what the worker never got can't allow it anything");
}

#[tokio::test]
async fn a_message_can_go_to_both() {
    let hub = hub();
    let (agent, mut runner, bot) = bot_chat(&hub).await;
    tell(&hub, Caller::User, agent, "both", vec![to(bot), WORKER]).await.unwrap();
    let (_, start) = next_start(&mut runner).await;
    assert_eq!(start.message.text, "[Also sent to @Helper]\nboth");
    assert_eq!(bots_wait(&hub).await, 1);
}

#[tokio::test]
async fn only_the_bot_that_began_the_chat_can_be_tagged() {
    let hub = hub();
    let (agent, _runner, bot) = bot_chat(&hub).await;
    let other = a_bot(&hub, "Other", bot_rights(load(&hub, agent).await.machine)).await;
    let tag = async |bot| tell(&hub, Caller::User, agent, "x", vec![to(bot)]).await;
    assert_eq!(tag(ConnectionId::generate()).await, Err("bot_not_found"));
    assert_eq!(tag(other).await, Err("bot_not_found"), "it would never hear it");
    hub.write(move |tx| mute_connection(tx, Caller::User, bot, Some(agent), true)).await.unwrap();
    assert_eq!(tag(bot).await, Err("muted"));
    hub.write(move |tx| mute_connection(tx, Caller::User, bot, Some(agent), false)).await.unwrap();
    hub.write(move |tx| remove_connection(tx, Caller::User, bot)).await.unwrap();
    assert_eq!(tag(bot).await, Err("bot_not_found"));
}

#[tokio::test]
async fn a_bot_tags_the_user_in_its_own_chat() {
    let hub = hub();
    let machine = hub.pair().await;
    let bot = a_bot(&hub, "Helper", bot_rights(machine)).await;
    let me = Caller::Outside(bot);
    let mut runner = hub.connect(machine).await;
    let agent = crate::support::create(&hub, me, machine).await;
    prepare(&mut runner).await;
    tell(&hub, me, agent, "begin", vec![]).await.unwrap();
    let (command, start) = next_start(&mut runner).await;
    runner.done(command, &TurnStarted { session: None }).await;

    tell(&hub, me, agent, "Is that fine?", vec![USER]).await.unwrap();
    let mentions = hub.read(open_mentions).await;
    assert_eq!((mentions[0].agent, mentions[0].text.as_str()), (agent, "Is that fine?"));
    assert!(mentions[0].can_answer);
    assert!(load(&hub, agent).await.reading.unread);
    let waiting = hub.read(move |connection| waiting_messages(connection, agent)).await;
    assert!(waiting.is_empty(), "the worker isn't told: {waiting:?}");
    end(&mut runner, start.turn, Outcome::Finished).await;

    assert_eq!(tell(&hub, me, agent, "x", vec![to(bot)]).await, Err("bots_not_for_you"));
    tell(&hub, Caller::User, agent, "Yes", vec![to(bot)]).await.unwrap();
    assert_eq!(needs_user(&hub).await, 0, "any message of the user in the chat solves it");
}

#[tokio::test]
async fn a_worker_tags_the_bot_and_the_user_by_name() {
    let hub = hub();
    let (agent, mut runner, bot) = bot_chat(&hub).await;
    reply(&hub, &mut runner, agent, "@Helper and @you, which one?").await;
    let entry = newest(&hub, agent).await;
    assert_eq!(entry.content["tags"], json!([{ "kind": "user" }, { "kind": "bot", "bot": bot }]));
    let waiting = hub.read(waiting_for_bots).await;
    assert!(waiting.iter().any(|one| one.entry == entry.id && one.by_worker));
    let mention = hub.read(open_mentions).await.remove(0);
    assert_eq!((mention.entry, mention.author), (entry.id, None));

    let mute = |on| hub.write(move |tx| mute_connection(tx, Caller::User, bot, None, on));
    mute(true).await.unwrap();
    reply(&hub, &mut runner, agent, "@Helper?").await;
    mute(false).await.unwrap();
    assert_eq!(bots_wait(&hub).await, 1, "a muted bot gets nothing");
}

#[tokio::test]
async fn names_mean_nothing_in_a_chat_of_the_user() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    a_bot(&hub, "Helper", bot_rights(load(&hub, agent).await.machine)).await;
    talk(&hub, &mut runner, agent, "first").await;
    reply(&hub, &mut runner, agent, "@Helper and @you, which one?").await;
    assert_eq!((bots_wait(&hub).await, needs_user(&hub).await), (0, 0));
}

#[tokio::test]
async fn a_bot_and_a_worker_stop_after_ten_messages() {
    let hub = hub();
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let bot = a_bot(&hub, "Helper", bot_rights(machine)).await;
    let me = Caller::Outside(bot);
    let agent = crate::support::create(&hub, me, machine).await;
    prepare(&mut runner).await;
    // Each round is one message of the bot and one of the worker.
    for round in 0..5 {
        tell(&hub, me, agent, "more", vec![]).await.unwrap_or_else(|error| panic!("{round}: {error}"));
        crate::support::finish_next(&mut runner, "done").await;
    }
    assert_eq!(hub.read(held_talks).await.len(), 0);
    let held = tell(&hub, me, agent, "even more", vec![]).await.unwrap();
    let waiting = hub.read(move |connection| waiting_messages(connection, agent)).await;
    assert_eq!((waiting[0].id, waiting[0].held, waiting[0].state), (held, true, MessageState::Waiting));
    assert_eq!(hub.read(held_talks).await[0].bot.name, "Helper");
    assert_eq!(runner.pending().await.len(), 0, "the worker hears nothing of it");
    assert_eq!(tell(&hub, me, agent, "and more", vec![]).await, Err("waits_for_user"));
    let into_turn = NewMessage { text: "x".into(), delivery: Delivery::ThisTurn, ..NewMessage::default() };
    let sent = hub.write(move |tx| huxflux_agents::send_message(tx, me, agent, into_turn)).await;
    assert_eq!(sent.unwrap_err().code(), "waits_for_user");

    hub.write(move |tx| work_finished(tx, agent)).await.unwrap();
    assert_eq!(hub.read(held_talks).await.len(), 0);
    crate::support::finish_next(&mut runner, "done").await;
    tell(&hub, me, agent, "next", vec![]).await.expect("it counts from nothing again");
}

#[tokio::test]
async fn a_message_of_the_user_lets_them_go_on() {
    let hub = hub();
    let (agent, mut runner, _) = bot_chat(&hub).await;
    for _ in 0..9 {
        // A worker that only talks to a bot is stopped as well.
        hub.write(move |tx| huxflux_agents::tell_agent(tx, agent, "test".into(), "go".into())).await.unwrap();
        crate::support::finish_next(&mut runner, "@Helper?").await;
    }
    assert_eq!(bots_wait(&hub).await, 8, "after the two messages at the beginning");
    assert_eq!(hub.read(held_talks).await.len(), 1);
    say(&hub, agent, "Go on").await;
    assert_eq!(hub.read(held_talks).await.len(), 0);
    assert_eq!(bots_wait(&hub).await, 9);
}

#[tokio::test]
async fn a_question_in_the_turn_of_the_bot_counts_once() {
    let hub = hub();
    let (agent, mut runner, bot) = bot_chat(&hub).await;
    for _ in 0..4 {
        tell(&hub, Caller::Outside(bot), agent, "more", vec![]).await.unwrap();
        crate::support::finish_next(&mut runner, "@Helper?").await;
    }
    assert_eq!((bots_wait(&hub).await, hub.read(held_talks).await.len()), (4, 0), "ten messages");
}

#[tokio::test]
async fn the_same_key_with_other_tags_is_another_message() {
    let hub = hub();
    let (agent, _runner, bot) = bot_chat(&hub).await;
    let send = |tags| {
        let new = NewMessage { text: "x".into(), tags, key: Some("one".into()), ..NewMessage::default() };
        hub.write(move |tx| huxflux_agents::send_message(tx, Caller::User, agent, new))
    };
    let first = send(vec![to(bot)]).await.unwrap();
    assert_eq!(send(vec![to(bot)]).await.unwrap(), first);
    assert_eq!(bots_wait(&hub).await, 1, "it is sent once");
    assert_eq!(send(vec![]).await.unwrap_err().code(), "key_reused");
}

#[tokio::test]
async fn nothing_that_waits_for_the_user_gets_into_the_running_turn() {
    let hub = hub();
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let me = Caller::Outside(a_bot(&hub, "Helper", bot_rights(machine)).await);
    let agent = crate::support::create(&hub, me, machine).await;
    prepare(&mut runner).await;
    for _ in 0..10 {
        tell(&hub, me, agent, "more", vec![]).await.unwrap();
    }
    let (command, _) = next_start(&mut runner).await;
    runner.done(command, &TurnStarted { session: Some("one".into()) }).await;
    let new = NewMessage { text: "now".into(), delivery: Delivery::ThisTurn, ..NewMessage::default() };
    hub.write(move |tx| huxflux_agents::send_message(tx, me, agent, new)).await.unwrap();
    assert_eq!(hub.read(held_talks).await.len(), 1);
    assert_eq!(runner.pending().await.len(), 0);
}

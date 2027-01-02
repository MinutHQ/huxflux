use huxflux_agents::{
    AsCommand, Entry, NewCopy, NewMessage, NewReply, copy_agent, go_back, send_message, transcript,
    transcript_after, transcript_around, user_message, waiting_messages, words_for_bot,
};
use huxflux_kernel::{AgentId, EntryId};
use huxflux_policy::Caller;
use huxflux_protocol::{Outcome, Tag, TurnStarted};
use huxflux_testkit::Hub;
use serde_json::{Value, json};

use crate::support::{bot_chat, end, finish_next, hub, next_start, ready_agent, reply, say, start, talk};

fn answer(entry: EntryId, part: Option<&str>, text: &str) -> NewMessage {
    let reply_to = Some(NewReply { entry, part: part.map(ToOwned::to_owned) });
    NewMessage { text: text.into(), reply_to, ..NewMessage::default() }
}

async fn send(hub: &Hub, to: AgentId, new: NewMessage) -> Result<EntryId, &'static str> {
    hub.write(move |tx| send_message(tx, Caller::User, to, new)).await.map_err(|error| error.code())
}

async fn all(hub: &Hub, agent: AgentId) -> Vec<Entry> {
    hub.read(move |connection| transcript(connection, agent, None, 100)).await
}

async fn quote_of(hub: &Hub, agent: AgentId, text: &str) -> Value {
    let found = all(hub, agent)
        .await
        .into_iter()
        .find(|entry| entry.content.get("text").is_some_and(|found| found == text));
    found.unwrap().content.get("reply_to").cloned().unwrap()
}

#[tokio::test]
async fn the_agent_reads_what_is_answered_and_apps_get_it_apart() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "Shall I delete it?\n\nIt is old.").await;
    let new = answer(said, None, "Yes");
    let sent = send(&hub, agent, new.clone()).await.unwrap();
    let (command, start) = next_start(&mut runner).await;
    assert_eq!(
        start.message.text,
        "[In reply to what you said]\n> Shall I delete it?\n>\n> It is old.\n\nYes"
    );
    runner.done(command, &TurnStarted { session: Some("one".into()) }).await;
    let entries = all(&hub, agent).await;
    let position = entries.iter().find(|entry| entry.id == said).unwrap().position;
    let expected = json!({ "entry": said, "author": null, "text": "Shall I delete it?\n\nIt is old.",
        "is_part": false, "position": position });
    assert_eq!(entries[0].content["reply_to"], expected);
    assert_eq!((entries[0].id, &entries[0].content["text"]), (sent, &json!("Yes")));
    let proof = hub.read(move |connection| user_message(connection, agent, "delete it")).await;
    assert_eq!(proof, None, "the user didn't say what they quote");
}

#[tokio::test]
async fn some_words_of_a_message_are_enough() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (own, _) = talk(&hub, &mut runner, agent, "First, second and third").await;
    send(&hub, agent, answer(own, Some(" second "), "Forget this")).await.unwrap();
    let (_, start) = next_start(&mut runner).await;
    assert_eq!(start.message.text, "[In reply to the user's own message]\n> second\n\nForget this");
}

#[tokio::test]
async fn an_app_can_go_to_what_was_answered_as_long_as_it_is_there() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let said = reply(&hub, &mut runner, agent, "two").await;
    send(&hub, agent, answer(said, None, "three")).await.unwrap();
    finish_next(&mut runner, "done").await;
    let around = hub.read(move |connection| transcript_around(connection, agent, said, 3)).await;
    assert_eq!(around.len(), 3);
    assert_eq!(around[1].id, said, "one is newer and one is older");
    let (old, new) = (around[2].position, around[0].id);
    let after = hub.read(move |connection| transcript_after(connection, agent, old, 2)).await;
    assert_eq!(after.iter().map(|entry| entry.id).collect::<Vec<_>>(), [new, said]);

    let to = all(&hub, agent).await.iter().find(|entry| entry.content["text"] == "go on").unwrap().id;
    hub.write(move |tx| go_back(tx, Caller::User, agent, to, false)).await.unwrap();
    let gone = hub.write(move |tx| transcript_around(tx.connection(), agent, said, 3)).await;
    assert_eq!(gone.map(drop).map_err(|error| error.code()), Err("entry_not_found"));
    assert_eq!(send(&hub, agent, answer(said, None, "x")).await, Err("entry_not_found"));
}

#[tokio::test]
async fn a_message_that_waited_while_the_user_went_back_still_has_its_quote() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let said = reply(&hub, &mut runner, agent, "two").await;
    let to = all(&hub, agent).await.iter().find(|entry| entry.content["text"] == "go on").unwrap().id;
    say(&hub, agent, "three").await;
    let turn = start(&mut runner, "three").await;
    send(&hub, agent, answer(said, None, "four")).await.unwrap();
    let waiting = hub.read(move |connection| waiting_messages(connection, agent)).await;
    assert!(waiting[0].reply_to.as_ref().unwrap().position.is_some());
    end(&mut runner, turn, Outcome::UsageLimit { message: "Later".into(), resets_at_ms: None }).await;
    hub.write(move |tx| go_back(tx, Caller::User, agent, to, false)).await.unwrap();
    let (command, start) = next_start(&mut runner).await;
    assert!(start.message.text.ends_with("> two\n\nfour"), "{}", start.message.text);
    runner.done(command, &TurnStarted { session: Some("one".into()) }).await;
    let quote = quote_of(&hub, agent, "four").await;
    assert_eq!((&quote["text"], &quote["position"]), (&json!("two"), &Value::Null));
}

#[tokio::test]
async fn a_copy_answers_its_own_entries() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "two").await;
    send(&hub, agent, answer(said, None, "three")).await.unwrap();
    finish_next(&mut runner, "done").await;
    let new = NewCopy { before: None, after: None, files: false, name: None };
    let copy = hub.write(move |tx| copy_agent(tx, Caller::User, agent, new)).await.unwrap();
    let quote = quote_of(&hub, copy, "three").await;
    let same = all(&hub, copy).await.into_iter().find(|entry| entry.content["text"] == "two").unwrap();
    assert_eq!((&quote["entry"], &quote["position"]), (&json!(same.id), &json!(same.position)));
    assert_ne!(same.id, said);
}

#[tokio::test]
async fn what_cannot_be_answered_is_refused() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let said = reply(&hub, &mut runner, agent, "two").await;
    assert_eq!(send(&hub, agent, answer(EntryId::generate(), None, "x")).await, Err("entry_not_found"));
    let (other, _) = ready_agent(&hub).await;
    assert_eq!(send(&hub, other, answer(said, None, "x")).await, Err("entry_not_found"));
    let command = NewMessage { command: AsCommand::Always, ..answer(said, None, "/review") };
    assert_eq!(send(&hub, agent, command).await, Err("command_in_reply"));
    let again = |entry| NewMessage { key: Some("one".into()), ..answer(entry, None, "Yes") };
    let first = send(&hub, agent, again(said)).await;
    assert!(first.is_ok());
    assert_eq!(send(&hub, agent, again(said)).await, first);
    let own = all(&hub, agent).await.last().unwrap().id;
    let other = NewMessage { key: Some("one".into()), ..answer(own, None, "Yes") };
    assert_eq!(send(&hub, agent, other).await, Err("key_reused"));
}

#[tokio::test]
async fn a_bot_gets_the_words_that_the_user_answers() {
    let hub = hub();
    let (agent, mut runner, bot) = bot_chat(&hub).await;
    let said = reply(&hub, &mut runner, agent, "Plan A").await;
    let new = NewMessage { tags: vec![Tag::Bot { bot }], ..answer(said, None, "What do you think?") };
    let sent = send(&hub, agent, new).await.unwrap();
    let words = hub.read(move |connection| words_for_bot(connection, sent)).await;
    assert_eq!(words, "> Plan A\n\nWhat do you think?");
}

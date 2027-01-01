//! Messages to bots, and their answers.

use std::time::Duration;

use huxflux_access::mute_connection;
use huxflux_agents::waiting_for_bots;
use huxflux_links::EXTENSION;
use huxflux_policy::Caller;
use huxflux_protocol::Tag;
use serde_json::{Value, json};

use crate::support::{Pair, pair, turn};

fn task(state: &str, text: Option<&str>) -> Value {
    let message = text.map(|text| json!({ "parts": [{ "text": text }] }));
    json!({ "id": "task", "contextId": "talk", "status": { "state": state, "message": message } })
}

async fn is_waiting(pair: &Pair) -> bool {
    !pair.hub.read(waiting_for_bots).await.is_empty()
}

#[tokio::test]
async fn a_bot_is_told_who_writes_and_its_answer_comes_into_the_chat() {
    let pair = pair().await;
    let (_, bot) = pair.linked().await;
    let (agent, _runner) = pair.worker().await;
    let entry = pair.say(agent, "Which one?", vec![Tag::Bot { bot }]).await;
    pair.work().await;
    let (to, message) = pair.other.heard().remove(0);
    assert_eq!((to.as_str(), &message["messageId"]), ("helper", &json!(entry)));
    let robin = json!({ "id": "robin", "name": "Robin" });
    let from = json!({ "kind": "person", "id": "robin", "name": "Robin" });
    assert_eq!(message["metadata"][EXTENSION], json!({ "from": from, "for": robin }));
    assert_eq!(pair.said(agent).await.last().unwrap(), "I heard: Which one?");
    assert!(!is_waiting(&pair).await);
    pair.work().await;
    assert_eq!(pair.other.heard().len(), 1);

    pair.say(agent, "And now?", vec![Tag::Bot { bot }]).await;
    pair.work().await;
    assert_eq!(pair.other.heard()[1].1["contextId"], "talk", "it is the same conversation there");
}

#[tokio::test]
async fn words_of_a_worker_are_never_given_as_those_of_the_user() {
    let pair = pair().await;
    let (_, bot) = pair.linked().await;
    let (agent, mut runner) = pair.worker().await;
    pair.say(agent, "Hello", vec![Tag::Bot { bot }]).await;
    pair.work().await;
    pair.say(agent, "Ask the helper", vec![]).await;
    turn(&mut runner, "@Helper, which one?").await;
    pair.work().await;
    let (_, message) = pair.other.heard().pop().unwrap();
    let said = &message["metadata"][EXTENSION];
    assert_eq!(said["from"], json!({ "kind": "agent", "name": "worker" }));
    assert_eq!(said["for"]["id"], "robin");
    let told = turn(&mut runner, "Thanks").await;
    assert!(told.starts_with("[Helper, a bot in Northwind, not the user."), "{told}");
}

#[tokio::test]
async fn it_waits_for_a_bot_that_needs_longer() {
    let pair = pair().await;
    let (_, bot) = pair.linked().await;
    let (agent, _runner) = pair.worker().await;
    pair.other.will_answer("helper", 200, json!({ "task": task("TASK_STATE_WORKING", None) }));
    pair.other.set_task("task", task("TASK_STATE_WORKING", None));
    pair.say(agent, "Look it up", vec![Tag::Bot { bot }]).await;
    pair.work().await;
    pair.later(Duration::from_secs(5)).await;
    assert!(is_waiting(&pair).await);
    pair.other.set_task("task", task("TASK_STATE_INPUT_REQUIRED", Some("In which year?")));
    pair.later(Duration::from_mins(1)).await;
    assert_eq!(pair.said(agent).await.last().unwrap(), "In which year?");
    pair.say(agent, "This year", vec![Tag::Bot { bot }]).await;
    pair.work().await;
    let heard = pair.other.heard();
    assert_eq!((heard.len(), &heard[1].1["taskId"]), (2, &json!("task")), "it was sent only once");
}

#[tokio::test]
async fn a_conversation_that_is_gone_there_starts_again() {
    let pair = pair().await;
    let (_, bot) = pair.linked().await;
    let (agent, _runner) = pair.worker().await;
    pair.say(agent, "One", vec![Tag::Bot { bot }]).await;
    pair.work().await;
    pair.other.will_answer("helper", 404, json!({}));
    pair.say(agent, "Two", vec![Tag::Bot { bot }]).await;
    pair.work().await;
    pair.work().await;
    let heard = pair.other.heard();
    assert_eq!((heard.len(), heard[2].1.get("contextId")), (3, None));
    assert_eq!(pair.said(agent).await.last().unwrap(), "I heard: Two");
}

#[tokio::test]
async fn a_token_that_stops_working_is_renewed_once() {
    let pair = pair().await;
    let (_, bot) = pair.linked().await;
    let (agent, _runner) = pair.worker().await;
    pair.other.forget_token();
    for text in ["One", "Two", "Three"] {
        pair.say(agent, text, vec![Tag::Bot { bot }]).await;
    }
    pair.work().await;
    assert_eq!((pair.other.heard().len(), pair.other.renewals()), (3, 1));
}

#[tokio::test]
async fn it_gives_up_in_the_end() {
    let pair = pair().await;
    let (_, bot) = pair.linked().await;
    let (agent, _runner) = pair.worker().await;
    for _ in 0..20 {
        pair.other.will_answer("helper", 503, json!({}));
    }
    pair.say(agent, "Hello", vec![Tag::Bot { bot }]).await;
    for _ in 0..10 {
        pair.later(Duration::from_mins(5)).await;
        assert!(is_waiting(&pair).await);
    }
    pair.later(Duration::from_mins(5)).await;
    assert!(!is_waiting(&pair).await);
    assert_eq!(pair.other.heard().len(), 11);
}

#[tokio::test]
async fn a_muted_or_removed_bot_gets_nothing() {
    let pair = pair().await;
    let (link, bot) = pair.linked().await;
    let (agent, _runner) = pair.worker().await;
    pair.say(agent, "One", vec![Tag::Bot { bot }]).await;
    pair.hub.write(move |tx| mute_connection(tx, Caller::User, bot, None, true)).await.unwrap();
    pair.work().await;
    assert!(!is_waiting(&pair).await);
    pair.hub.write(move |tx| mute_connection(tx, Caller::User, bot, None, false)).await.unwrap();
    pair.say(agent, "Two", vec![Tag::Bot { bot }]).await;
    pair.hub.write(move |tx| huxflux_links::end_link(tx, Some(Caller::User), link)).await.unwrap();
    pair.work().await;
    assert!(!is_waiting(&pair).await);
    assert_eq!(pair.other.heard(), []);
}

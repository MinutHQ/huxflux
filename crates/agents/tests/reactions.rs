use crate::support::{
    activity, can_read, end, hub, load, message_state, next_start, ready_agent, say, start, working_agent,
};
use huxflux_agents::{Activity, is_active, transcript};
use huxflux_files::Who;
use huxflux_kernel::{AgentId, EntryId, FileHash, Token};
use huxflux_machines::remove_machine;
use huxflux_policy::Caller;
use huxflux_protocol::{
    AGENT_TOKEN, AgentToken, Outcome, RUNNING, Running, STOP_TURN, StopTurn, TURN_ENTRY, TURN_TEXT,
    TurnEntry, TurnStarted, TurnText,
};
use huxflux_testkit::Knock;
use huxflux_tools::{Role, Tools, call_tool, offer_tools};
use huxflux_workspaces::remove_workspace;
use serde_json::json;

#[tokio::test]
async fn an_unreachable_machine_does_not_mean_stopped() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    hub.write(huxflux_machines::disconnect_all).await.unwrap();
    assert_eq!(activity(&hub, agent).await, Activity::Unreachable);
    runner.reconnect(&hub).await;
    runner.say(RUNNING, &Running { turns: vec![turn] }).await;
    assert_eq!(activity(&hub, agent).await, Activity::Working);
}

#[tokio::test]
async fn a_turn_that_died_with_its_machine_ends_and_the_queue_continues() {
    let hub = hub();
    let (agent, mut runner, _) = working_agent(&hub).await;
    say(&hub, agent, "next").await;
    runner.reconnect(&hub).await;
    runner.say(RUNNING, &Running { turns: vec![] }).await;
    start(&mut runner, "next").await;
}

#[tokio::test]
async fn a_turn_that_has_not_arrived_yet_is_not_lost() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let message = say(&hub, agent, "a").await;
    runner.reconnect(&hub).await;
    runner.say(RUNNING, &Running { turns: vec![] }).await;
    assert_eq!(activity(&hub, agent).await, Activity::Starting);
    start(&mut runner, "a").await;
    assert_eq!(message_state(&hub, message).await, "delivered");
}

#[tokio::test]
async fn a_turn_the_hub_has_ended_is_stopped_on_the_machine() {
    let hub = hub();
    let (_, mut runner, turn) = working_agent(&hub).await;
    end(&mut runner, turn, Outcome::Finished).await;
    runner.say(RUNNING, &Running { turns: vec![turn] }).await;
    let (_, stop) = runner.expect::<StopTurn>(STOP_TURN).await;
    assert_eq!(stop.turn, turn);
}

#[tokio::test]
async fn images_from_an_agent_are_stored_as_files() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let image = json!({ "type": "image", "mimeType": "image/gif", "data": "R0lGODlhAgADAA==" });
    let not_an_image = json!({ "type": "image", "data": "%%%" });
    let call = json!({ "title": "Look", "content": [{ "type": "content", "content": image }, not_an_image] });
    let id = EntryId::generate();
    for title in ["Look", "Looked"] {
        let mut content = call.clone();
        content["title"] = title.into();
        runner.say(TURN_ENTRY, &TurnEntry { turn, id, kind: "tool_call".into(), content }).await;
    }
    let content = hub.read(move |c| transcript(c, agent, None, 1)).await[0].content.clone();
    let hash = FileHash::of(b"GIF89a\x02\0\x03\0");
    let file = json!({ "hash": hash, "size": 10, "media_type": "image/gif", "width": 2, "height": 3 });
    let stored = json!({ "type": "image", "mimeType": "image/gif", "file": file });
    let expected = json!([{ "type": "content", "content": stored }, not_an_image]);
    assert_eq!((&content["title"], &content["content"]), (&json!("Looked"), &expected));
    assert!(can_read(&hub, Who::User, hash).await);
}

#[tokio::test]
async fn output_is_kept_in_order_and_the_conversation_continues() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let first = hub.read(move |connection| transcript(connection, agent, None, 1)).await[0].id;
    let entry =
        |id, text: &str| TurnEntry { turn, id, kind: "text".into(), content: json!({ "text": text }) };
    let (a, b, unknown) = (EntryId::generate(), EntryId::generate(), EntryId::generate());
    let more = |id, text: &str| TurnText { turn, id, text: text.into() };
    runner.say(TURN_ENTRY, &entry(a, "wrong")).await;
    runner.say(TURN_TEXT, &more(a, " text")).await;
    runner.say(TURN_ENTRY, &entry(a, "a")).await;
    runner.say(TURN_ENTRY, &entry(first, "the user's message can't be replaced")).await;
    runner.say(TURN_TEXT, &more(unknown, "skipped")).await;
    runner.say(TURN_ENTRY, &entry(b, "b")).await;
    for text in [" and", " more \"b\""] {
        runner.say(TURN_TEXT, &more(b, text)).await;
    }
    end(&mut runner, turn, Outcome::Finished).await;
    runner.say(TURN_ENTRY, &entry(EntryId::generate(), "too late")).await;

    let newest = hub.read(move |connection| transcript(connection, agent, None, 2)).await;
    let texts: Vec<_> = newest.iter().map(|entry| entry.content["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["b and more \"b\"", "a"]);
    let before = newest.last().map(|entry| entry.position);
    let older = hub.read(move |connection| transcript(connection, agent, before, 10)).await;
    let older: Vec<_> = older.iter().map(|entry| &entry.content["text"]).collect();
    assert_eq!(older, ["first"]);

    say(&hub, agent, "more").await;
    let (_, next) = next_start(&mut runner).await;
    assert_eq!(next.session.as_deref(), Some("session-1"));
}

#[tokio::test]
async fn another_machine_cannot_speak_for_the_agent() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "a").await;
    let (command, sent) = next_start(&mut runner).await;
    let mut other = hub.connect(hub.pair().await).await;
    other.done(command, &TurnStarted { session: Some("stolen".into()) }).await;
    end(&mut other, sent.turn, Outcome::Finished).await;
    other.say(RUNNING, &Running { turns: vec![] }).await;
    assert_eq!(load(&hub, agent).await.activity, Activity::Starting);
}

/// A runner with a fault must not make the hub send the same command forever.
#[tokio::test]
async fn a_reply_that_makes_no_sense_is_not_asked_for_again() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "a").await;
    let (command, _) = next_start(&mut runner).await;
    runner.done(command, &json!("nonsense")).await;
    runner.reconnect(&hub).await;
    assert_eq!(runner.pending().await, []);
}

#[tokio::test]
async fn an_agent_gets_its_tools_and_only_its_own_machine_gives_it_a_token() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let tools = || Tools::new(vec![Box::new(Knock { name: "knock", roles: vec![Role::Worker] })], is_active);
    let offered = tools().unwrap();
    hub.write(move |tx| offer_tools(tx, &offered)).await.unwrap();
    say(&hub, agent, "hello").await;
    assert_eq!(next_start(&mut runner).await.1.tools, ["knock"]);

    let token = Token::generate("agent").unwrap();
    let call = async || {
        let (tools, token) = (tools().unwrap(), token.clone());
        let called = hub.write(move |tx| call_tool(tx, &tools, token.reveal(), "knock", json!({})));
        called.await.err().map(|error| error.code())
    };
    let report = AgentToken { agent, hash: token.hash() };
    let elsewhere = hub.pair().await;
    hub.connect(elsewhere).await.say(AGENT_TOKEN, &report).await;
    assert_eq!(call().await, Some("unknown_agent"), "another machine can't act as this agent");
    runner.say(AGENT_TOKEN, &report).await;
    assert_eq!(call().await, None);

    let machine = load(&hub, agent).await.machine;
    hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    assert_eq!(call().await, Some("unknown_agent"), "its machine is gone");
}

#[tokio::test]
async fn an_agent_without_a_workspace_can_call_nothing() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    assert!(hub.read(move |connection| is_active(connection, agent)).await);
    let workspace = load(&hub, agent).await.workspace;
    hub.write(move |tx| remove_workspace(tx, Caller::User, workspace, true)).await.unwrap();
    assert!(!hub.read(move |connection| is_active(connection, agent)).await);
    assert!(!hub.read(|connection| is_active(connection, AgentId::generate())).await);
}

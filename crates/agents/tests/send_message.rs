use crate::support::{
    activity, as_agent, can_read, create, end, hub, lead, load, message_state, next_start, prepare,
    ready_agent, say, send, start, upload, working_agent,
};
use huxflux_agents::{
    Activity, Delivery, NewAttachment, NewMessage, cancel_message, send_message, stop_agent, transcript,
};
use huxflux_files::Who;
use huxflux_kernel::{EntryId, FileHash};
use huxflux_policy::Caller;
use huxflux_protocol::{
    Attachment, Failure, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, SEND_INPUT, SendInput, TurnStarted,
};
use serde_json::json;

#[tokio::test]
async fn it_starts_a_turn_and_counts_as_delivered_once_the_machine_confirms() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let message = say(&hub, agent, "hello").await;
    assert_eq!(activity(&hub, agent).await, Activity::Starting);
    assert_eq!(message_state(&hub, message).await, "waiting");

    let turn = start(&mut runner, "hello").await;
    assert_eq!(activity(&hub, agent).await, Activity::Working);
    assert_eq!(message_state(&hub, message).await, "delivered");
    let entries = hub.read(move |connection| transcript(connection, agent, None, 10)).await;
    assert_eq!(entries.first().map(|entry| (entry.id, entry.turn)), Some((message, turn)));
    assert_eq!(entries.first().and_then(|entry| entry.content.get("text")), Some(&"hello".into()));
}

#[tokio::test]
async fn queued_messages_go_one_by_one_however_a_turn_ends() {
    let hub = hub();
    let (agent, mut runner, mut turn) = working_agent(&hub).await;
    let texts = ["a", "b", "c"];
    for text in texts {
        say(&hub, agent, text).await;
    }
    assert_eq!(load(&hub, agent).await.waiting_messages, 3);
    let failure = Failure { code: "crash".into(), message: String::new() };
    for (text, outcome) in
        texts.into_iter().zip([Outcome::Finished, Outcome::Stopped, Outcome::Failed(failure)])
    {
        end(&mut runner, turn, outcome).await;
        turn = start(&mut runner, text).await;
    }
    end(&mut runner, turn, Outcome::Finished).await;
    assert_eq!(activity(&hub, agent).await, Activity::Idle);
    assert_eq!(runner.pending().await, []);
}

#[tokio::test]
async fn it_waits_for_the_workspace() {
    let hub = hub();
    let machine = hub.pair().await;
    let agent = create(&hub, Caller::User, machine).await;
    say(&hub, agent, "early").await;
    let mut runner = hub.connect(machine).await;
    assert_eq!(activity(&hub, agent).await, Activity::Queued);
    prepare(&mut runner).await;
    start(&mut runner, "early").await;
}

#[tokio::test]
async fn it_fails_with_the_reason_if_there_will_be_no_workspace() {
    let hub = hub();
    let machine = hub.pair().await;
    let agent = create(&hub, Caller::User, machine).await;
    let messages = [say(&hub, agent, "a").await, say(&hub, agent, "b").await];
    let mut runner = hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.fail(command, "disk_full").await;
    for message in messages {
        assert_eq!(message_state(&hub, message).await, "failed");
    }
    assert_eq!(activity(&hub, agent).await, Activity::Idle);
    let refused = send(&hub, Caller::User, agent, "c", Delivery::NextTurn).await;
    assert_eq!(refused.unwrap_err().code(), "no_workspace");
}

#[tokio::test]
async fn a_failed_start_is_not_repeated_forever() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (first, second) = (say(&hub, agent, "a").await, say(&hub, agent, "b").await);
    let (command, _) = next_start(&mut runner).await;
    runner.fail(command, "harness_missing").await;
    assert_eq!(message_state(&hub, first).await, "failed");
    start(&mut runner, "b").await;
    assert_eq!(message_state(&hub, second).await, "delivered");
}

#[tokio::test]
async fn it_can_go_into_the_running_turn() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    say(&hub, agent, "later").await;
    let now = send(&hub, Caller::User, agent, "now", Delivery::ThisTurn).await.unwrap();
    let (command, input) = runner.expect::<SendInput>(SEND_INPUT).await;
    assert_eq!((input.turn, input.message.text.as_str()), (turn, "now"));
    assert_eq!(message_state(&hub, now).await, "waiting");
    runner.done(command, &()).await;
    assert_eq!(message_state(&hub, now).await, "delivered");
    end(&mut runner, turn, Outcome::Finished).await;
    start(&mut runner, "later").await;
}

#[tokio::test]
async fn it_goes_into_the_next_turn_if_this_one_ends_first() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let message = send(&hub, Caller::User, agent, "just missed", Delivery::ThisTurn).await.unwrap();
    end(&mut runner, turn, Outcome::Finished).await;
    let (late, _) = runner.expect::<SendInput>(SEND_INPUT).await;
    runner.fail(late, "turn_ended").await;
    start(&mut runner, "just missed").await;
    assert_eq!(message_state(&hub, message).await, "delivered");
    assert_eq!(runner.pending().await, []);
}

#[tokio::test]
async fn it_can_join_a_turn_that_is_still_starting() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "a").await;
    send(&hub, Caller::User, agent, "and this", Delivery::ThisTurn).await.unwrap();
    let turn = start(&mut runner, "a").await;
    let (_, input) = runner.expect::<SendInput>(SEND_INPUT).await;
    assert_eq!((input.turn, input.message.text.as_str()), (turn, "and this"));
}

#[tokio::test]
async fn it_returns_to_the_queue_if_the_running_turn_cannot_take_it() {
    let hub = hub();
    let (agent, mut runner, _) = working_agent(&hub).await;
    let message = send(&hub, Caller::User, agent, "b", Delivery::ThisTurn).await.unwrap();
    let (command, _) = runner.expect::<SendInput>(SEND_INPUT).await;
    runner.fail(command, "not_supported").await;
    hub.write(move |tx| cancel_message(tx, Caller::User, message)).await.unwrap();
}

#[tokio::test]
async fn a_turn_that_is_stopping_does_not_swallow_it() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap();
    send(&hub, Caller::User, agent, "do this instead", Delivery::ThisTurn).await.unwrap();
    assert_eq!(runner.pending().await.len(), 1, "only the stop");
    end(&mut runner, turn, Outcome::Stopped).await;
    start(&mut runner, "do this instead").await;
}

#[tokio::test]
async fn sending_twice_with_one_key_sends_once() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let send = |text: &str| {
        let new = NewMessage { text: text.into(), key: Some("k".into()), ..NewMessage::default() };
        hub.write(move |tx| send_message(tx, Caller::User, agent, new))
    };
    let first: EntryId = send("a").await.unwrap();
    assert_eq!(send("a").await.unwrap(), first);
    assert_eq!(send("b").await.unwrap_err().code(), "key_reused");
    assert_eq!(load(&hub, agent).await.waiting_messages, 1);
}

#[tokio::test]
async fn files_reach_the_machine_of_the_agent_and_no_other() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let hash = upload(&hub, b"GIF89a\x02\0\x03\0", Who::User).await;
    let files = vec![NewAttachment { hash, name: " a.gif ".into() }];
    let new = NewMessage { files, key: Some("k".into()), ..NewMessage::default() };
    let twice = [new.clone(), new.clone()];
    for new in twice {
        hub.write(move |tx| send_message(tx, Caller::User, agent, new)).await.unwrap();
    }
    let other_files = NewMessage { files: Vec::new(), text: "x".into(), ..new };
    let refused = hub.write(move |tx| send_message(tx, Caller::User, agent, other_files)).await;
    assert_eq!(refused.unwrap_err().code(), "key_reused");

    let (command, start) = next_start(&mut runner).await;
    let (media_type, width, height) = (Some("image/gif".into()), Some(2), Some(3));
    let expected = Attachment { media_type, width, height, ..Attachment::new(hash, "a.gif", 10) };
    assert_eq!((start.message.text.as_str(), start.message.files), ("", vec![expected.clone()]));
    let machine = load(&hub, agent).await.machine;
    assert!(can_read(&hub, Who::Machine(machine), hash).await);
    assert!(!can_read(&hub, Who::Machine(hub.pair().await), hash).await);

    runner.done(command, &TurnStarted { session: None }).await;
    let entry = &hub.read(move |connection| transcript(connection, agent, None, 1)).await[0];
    assert_eq!(entry.content["files"], json!([expected]));
}

#[tokio::test]
async fn a_message_with_a_file_that_is_not_here_is_not_sent() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let theirs = upload(&hub, b"theirs", Who::Machine(hub.pair().await)).await;
    let mine = upload(&hub, b"mine", Who::User).await;
    let send = |files: &[(FileHash, &str)]| {
        let files = files.iter().map(|(hash, name)| NewAttachment { hash: *hash, name: (*name).into() });
        let new = NewMessage { text: "look".into(), files: files.collect(), ..NewMessage::default() };
        hub.write(move |tx| send_message(tx, Caller::User, agent, new))
    };
    assert_eq!(send(&[(mine, "a"), (theirs, "b")]).await.unwrap_err().code(), "file_not_found");
    assert_eq!(send(&[(mine, "../a")]).await.unwrap_err().code(), "invalid_file_name");
    assert_eq!(send(&[(mine, "a"); 21]).await.unwrap_err().code(), "too_many_files");
    assert_eq!(load(&hub, agent).await.waiting_messages, 0);
}

#[tokio::test]
async fn an_agent_sends_files_that_its_own_machine_uploaded() {
    let hub = hub();
    let (leader, _runner) = ready_agent(&hub).await;
    let worker = create(&hub, lead(&hub, leader).await, hub.pair().await).await;
    let machine = load(&hub, leader).await.machine;
    let hash = upload(&hub, b"plan", Who::Machine(machine)).await;
    let files = vec![NewAttachment { hash, name: "plan.md".into() }];
    let new = NewMessage { files, ..NewMessage::default() };
    hub.write(move |tx| send_message(tx, as_agent(leader), worker, new)).await.unwrap();
    assert!(can_read(&hub, Who::Machine(load(&hub, worker).await.machine), hash).await);
    assert!(can_read(&hub, Who::User, hash).await, "the user sees the same conversation");
}

#[tokio::test]
async fn agents_cannot_write_to_strangers() {
    let hub = hub();
    let machine = hub.pair().await;
    let (leader, stranger) =
        (create(&hub, Caller::User, machine).await, create(&hub, Caller::User, machine).await);
    let worker = create(&hub, lead(&hub, leader).await, machine).await;
    for (from, to, allowed) in [(leader, worker, true), (worker, leader, true), (stranger, worker, false)] {
        let sent = send(&hub, as_agent(from), to, "hi", Delivery::NextTurn).await;
        assert_eq!(sent.map_err(|error| error.code()).err(), (!allowed).then_some("agent_not_found"));
    }
}

use crate::support::{as_agent, end, hub, message_state, say, start, upload, working_agent};
use huxflux_agents::{NewAttachment, NewMessage, cancel_message, send_message};
use huxflux_files::Who;
use huxflux_policy::Caller;
use huxflux_protocol::Outcome;
use rusqlite::Connection;

#[tokio::test]
async fn a_message_that_was_taken_back_no_longer_keeps_its_files() {
    let hub = hub();
    let (agent, _runner, _) = working_agent(&hub).await;
    let hash = upload(&hub, b"a", Who::User).await;
    let files = vec![NewAttachment { hash, name: "a".into() }];
    let new = NewMessage { files, ..NewMessage::default() };
    let message = hub.write(move |tx| send_message(tx, Caller::User, agent, new)).await.unwrap();
    let uses = async || {
        let sql = "SELECT count(*) FROM files_uses WHERE used_by = ?1";
        let count = move |c: &Connection| Ok(c.query_row(sql, [message.to_string()], |row| row.get(0))?);
        hub.read::<u32>(count).await
    };
    assert_eq!(uses().await, 1);
    hub.write(move |tx| cancel_message(tx, Caller::User, message)).await.unwrap();
    assert_eq!(uses().await, 0);
}

#[tokio::test]
async fn only_a_message_in_the_queue_can_be_taken_back() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let (a, b) = (say(&hub, agent, "a").await, say(&hub, agent, "b").await);
    let not_theirs = hub.write(move |tx| cancel_message(tx, as_agent(agent), a)).await;
    assert_eq!(not_theirs.unwrap_err().code(), "message_not_found");
    for _ in 0..2 {
        hub.write(move |tx| cancel_message(tx, Caller::User, a)).await.unwrap();
    }
    assert_eq!(message_state(&hub, a).await, "cancelled");

    end(&mut runner, turn, Outcome::Finished).await;
    let on_its_way = hub.write(move |tx| cancel_message(tx, Caller::User, b)).await;
    assert_eq!(on_its_way.unwrap_err().code(), "already_sent");
    start(&mut runner, "b").await;
}

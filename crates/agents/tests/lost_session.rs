//! A harness that no longer has the conversation.

use crate::support::{end, hub, next_start, ready_agent, said, say, talk};
use huxflux_protocol::{Failure, Outcome, SESSION_LOST, TurnStarted};

fn lost() -> Failure {
    Failure { code: SESSION_LOST.into(), message: "No such session".into() }
}

#[tokio::test]
async fn the_conversation_goes_on_in_a_new_session_and_the_user_is_told() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    say(&hub, agent, "two").await;
    let (command, tried) = next_start(&mut runner).await;
    assert_eq!((tried.session.as_deref(), tried.handover), (Some("session of one"), false));
    runner.fail(command, SESSION_LOST).await;

    let (command, start) = next_start(&mut runner).await;
    assert_eq!((start.turn, start.message), (tried.turn, tried.message));
    assert_eq!((start.session, start.fork_at, start.handover), (None, None, true));
    runner.done(command, &TurnStarted { session: Some("new".into()) }).await;
    end(&mut runner, start.turn, Outcome::Finished).await;
    let now = said(&hub, agent).await;
    assert!(now.iter().any(|text| text.contains("goes on in a new session")), "{now:?}");

    let (_, start) = talk(&hub, &mut runner, agent, "three").await;
    assert_eq!((start.session.as_deref(), start.handover), (Some("new"), false));
}

#[tokio::test]
async fn it_is_tried_only_once() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    say(&hub, agent, "two").await;
    for _ in 0..2 {
        let (command, _) = next_start(&mut runner).await;
        runner.fail(command, SESSION_LOST).await;
    }
    let sql = "SELECT count(*) FROM agents_turns WHERE state = 'failed'";
    assert_eq!(
        hub.read(move |connection| Ok(connection.query_row(sql, [], |row| row.get::<_, u32>(0))?)).await,
        1
    );
    // The next message is the only start that is waiting.
    let (_, start) = talk(&hub, &mut runner, agent, "three").await;
    assert_eq!((start.session, start.handover), (None, true));
}

#[tokio::test]
async fn a_loss_that_shows_only_after_the_start_is_repaired_by_the_next_message() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    say(&hub, agent, "two").await;
    let (command, start) = next_start(&mut runner).await;
    runner.done(command, &TurnStarted { session: start.session }).await;
    say(&hub, agent, "three").await;
    end(&mut runner, start.turn, Outcome::Failed(lost())).await;
    let (_, start) = next_start(&mut runner).await;
    assert_eq!(start.message.text, "three");
    assert_eq!((start.session, start.handover), (None, true));
}

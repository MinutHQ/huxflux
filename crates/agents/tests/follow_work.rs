use crate::support::{end, hub, next_start, say, start, working_agent};
use huxflux_agents::{LimitChoice, Work, WorkState, answer_limit, cancel_message, stop_agent, work_for};
use huxflux_kernel::{AgentId, EntryId, TurnId};
use huxflux_policy::Caller;
use huxflux_protocol::{Outcome, STOP_TURN, StopTurn, TURN_ENTRY, TurnEntry, TurnStarted};
use huxflux_testkit::{Hub, Runner};
use serde_json::json;

async fn follow(hub: &Hub, message: EntryId) -> Work {
    hub.read(move |connection| work_for(connection, message)).await
}

async fn reply(runner: &mut Runner, turn: TurnId, text: &str) {
    let content = json!({ "text": text });
    runner.say(TURN_ENTRY, &TurnEntry { turn, id: EntryId::generate(), kind: "text".into(), content }).await;
}

async fn choose(hub: &Hub, agent: AgentId, choice: LimitChoice) {
    hub.write(move |tx| answer_limit(tx, Caller::User, agent, choice)).await.unwrap();
}

#[tokio::test]
async fn each_message_has_a_result_of_its_own() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    let (second, third) = (say(&hub, agent, "second").await, say(&hub, agent, "third").await);
    assert_eq!(follow(&hub, second).await.state, WorkState::Waiting);
    reply(&mut runner, first, "The first is done").await;
    end(&mut runner, first, Outcome::Finished).await;
    hub.write(move |tx| cancel_message(tx, Caller::User, third)).await.unwrap();
    assert_eq!(follow(&hub, third).await.state, WorkState::Stopped);

    let turn = start(&mut runner, "second").await;
    let going = follow(&hub, second).await;
    assert_eq!((going.state, going.turn, going.reply), (WorkState::Working, Some(turn), None));
    hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap();
    let (command, _) = runner.expect::<StopTurn>(STOP_TURN).await;
    runner.done(command, &()).await;
    assert_eq!(follow(&hub, second).await.state, WorkState::Working, "until it has really ended");
    end(&mut runner, turn, Outcome::Stopped).await;
    assert_eq!(follow(&hub, second).await.state, WorkState::Stopped);
}

#[tokio::test]
async fn a_usage_limit_in_the_middle_changes_nothing_about_the_result() {
    let hub = hub();
    let (agent, mut runner, before) = working_agent(&hub).await;
    end(&mut runner, before, Outcome::Finished).await;
    let message = say(&hub, agent, "second").await;
    let turn = start(&mut runner, "second").await;
    reply(&mut runner, turn, "Half done").await;
    let limit = || Outcome::UsageLimit { message: "Used up".into(), resets_at_ms: None };
    end(&mut runner, turn, limit()).await;
    let limited = follow(&hub, message).await;
    assert_eq!((limited.state, limited.reply.as_deref()), (WorkState::AtLimit, Some("Half done")));

    choose(&hub, agent, LimitChoice::TryNow).await;
    let (command, go_on) = next_start(&mut runner).await;
    runner.done(command, &TurnStarted { session: Some("session-1".into()) }).await;
    assert_eq!(follow(&hub, message).await.state, WorkState::Working);
    reply(&mut runner, go_on.turn, "All done").await;
    end(&mut runner, go_on.turn, Outcome::Finished).await;
    let done = follow(&hub, message).await;
    assert_eq!((done.state, done.reply.as_deref()), (WorkState::Finished, Some("All done")));
}

#[tokio::test]
async fn work_that_was_given_up_at_a_limit_has_failed() {
    let hub = hub();
    let (agent, mut runner, before) = working_agent(&hub).await;
    end(&mut runner, before, Outcome::Finished).await;
    let message = say(&hub, agent, "second").await;
    let turn = start(&mut runner, "second").await;
    end(&mut runner, turn, Outcome::UsageLimit { message: "Used up".into(), resets_at_ms: None }).await;
    say(&hub, agent, "third").await;
    hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap();
    let third = start(&mut runner, "third").await;
    let given_up = follow(&hub, message).await;
    assert_eq!(
        (given_up.state, given_up.turn),
        (WorkState::Failed, Some(turn)),
        "the next turn is another's"
    );
    end(&mut runner, third, Outcome::Finished).await;
}

#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_agents::{Activity, stop_agent};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_protocol::{Outcome, STOP_TURN, StopTurn, TurnStarted};
use huxflux_testkit::Hub;
use support::{
    activity, as_agent, create, end, hub, message_state, next_start, ready_agent, say, start, working_agent,
};

async fn stop(hub: &Hub, agent: AgentId) {
    hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap();
}

#[tokio::test]
async fn it_is_stopping_until_the_machine_says_it_ended() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    stop(&hub, agent).await;
    stop(&hub, agent).await;
    let (command, sent) = runner.expect::<StopTurn>(STOP_TURN).await;
    assert_eq!(sent.turn, turn);
    runner.done(command, &()).await;
    assert_eq!(activity(&hub, agent).await, Activity::Stopping);
    end(&mut runner, turn, Outcome::Stopped).await;
    assert_eq!(activity(&hub, agent).await, Activity::Idle);
    assert_eq!(runner.pending().await, [], "pressing stop twice sends it once");
    stop(&hub, agent).await;
    assert_eq!(runner.pending().await, [], "nothing to stop");
}

/// Today's server forgets a turn that starts just after a stop.
#[tokio::test]
async fn a_late_end_of_the_stopped_turn_does_not_touch_the_new_one() {
    let hub = hub();
    let (agent, mut runner, old) = working_agent(&hub).await;
    stop(&hub, agent).await;
    end(&mut runner, old, Outcome::Stopped).await;
    runner.pending().await;
    say(&hub, agent, "again").await;
    start(&mut runner, "again").await;
    end(&mut runner, old, Outcome::Stopped).await;
    assert_eq!(activity(&hub, agent).await, Activity::Working);
}

#[tokio::test]
async fn a_turn_can_be_stopped_before_it_has_started() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "a").await;
    stop(&hub, agent).await;
    let (start, sent) = next_start(&mut runner).await;
    runner.done(start, &TurnStarted { session: None }).await;
    assert_eq!(activity(&hub, agent).await, Activity::Stopping, "a late confirmation does not undo the stop");
    let (command, _) = runner.expect::<StopTurn>(STOP_TURN).await;
    runner.done(command, &()).await;
    end(&mut runner, sent.turn, Outcome::Stopped).await;
    assert_eq!(activity(&hub, agent).await, Activity::Idle);
}

#[tokio::test]
async fn a_turn_that_waits_for_its_workspace_stops_at_once() {
    let hub = hub();
    let machine = hub.pair().await;
    let agent = create(&hub, Caller::User, machine).await;
    let message = say(&hub, agent, "a").await;
    stop(&hub, agent).await;
    assert_eq!(activity(&hub, agent).await, Activity::Idle);
    assert_eq!(message_state(&hub, message).await, "cancelled");
}

#[tokio::test]
async fn a_machine_without_the_turn_ends_it() {
    let hub = hub();
    let (agent, mut runner, _) = working_agent(&hub).await;
    stop(&hub, agent).await;
    let (command, _) = runner.expect::<StopTurn>(STOP_TURN).await;
    runner.fail(command, "not_running").await;
    assert_eq!(activity(&hub, agent).await, Activity::Idle);
}

#[tokio::test]
async fn an_agent_can_stop_only_what_it_started() {
    let hub = hub();
    let machine = hub.pair().await;
    let leader = create(&hub, Caller::User, machine).await;
    let worker = create(&hub, as_agent(leader), machine).await;
    hub.write(move |tx| stop_agent(tx, as_agent(leader), worker)).await.unwrap();
    let upwards = hub.write(move |tx| stop_agent(tx, as_agent(worker), leader)).await;
    assert_eq!(upwards.unwrap_err().code(), "agent_not_found");
}

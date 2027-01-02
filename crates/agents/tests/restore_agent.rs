use crate::support::{as_agent, end, hub, load, ready_agent, say, start, working_agent};
use huxflux_agents::{archive_agent, is_active, restore_agent};
use huxflux_policy::Caller::User;
use huxflux_protocol::{Outcome, STOP_TURN, StopTurn};

#[tokio::test]
async fn it_is_back_with_what_waited_in_its_queue() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    say(&hub, agent, "second").await;
    hub.write(move |tx| archive_agent(tx, User, agent)).await.unwrap();
    runner.expect::<StopTurn>(STOP_TURN).await;
    end(&mut runner, turn, Outcome::Stopped).await;

    hub.write(move |tx| restore_agent(tx, User, agent)).await.unwrap();
    start(&mut runner, "second").await;
    assert_eq!(load(&hub, agent).await.archived_at_ms, None);
    assert!(hub.read(move |connection| is_active(connection, agent)).await);
}

#[tokio::test]
async fn restoring_before_the_old_turn_has_ended_starts_nothing_twice() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    say(&hub, agent, "second").await;
    hub.write(move |tx| archive_agent(tx, User, agent)).await.unwrap();
    hub.write(move |tx| restore_agent(tx, User, agent)).await.unwrap();
    runner.expect::<StopTurn>(STOP_TURN).await;
    assert!(runner.pending().await.is_empty(), "the first turn still runs");
    end(&mut runner, turn, Outcome::Stopped).await;
    start(&mut runner, "second").await;
}

#[tokio::test]
async fn only_the_user_can_and_one_that_is_not_archived_stays_as_it_is() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let refused = hub.write(move |tx| restore_agent(tx, as_agent(agent), agent)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    hub.write(move |tx| restore_agent(tx, User, agent)).await.unwrap();
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert!(!events.contains(&"agent.restored".to_owned()));
}

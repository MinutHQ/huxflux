use crate::support::{as_agent, hub, load, ready_agent};
use huxflux_agents::{archive_agent, pin_agent};
use huxflux_policy::Caller::User;

#[tokio::test]
async fn a_pin_keeps_its_time_and_stays_in_the_archive() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let pin = async |is_pinned| hub.write(move |tx| pin_agent(tx, User, agent, is_pinned)).await.unwrap();
    pin(true).await;
    let first = load(&hub, agent).await.pinned_at_ms;
    assert!(first.is_some());
    pin(true).await;
    hub.write(move |tx| archive_agent(tx, User, agent)).await.unwrap();
    assert_eq!(load(&hub, agent).await.pinned_at_ms, first);
    pin(false).await;
    assert_eq!(load(&hub, agent).await.pinned_at_ms, None);
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "agent.pinned_changed").count(), 2);
}

#[tokio::test]
async fn only_the_user_can_pin() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let refused = hub.write(move |tx| pin_agent(tx, as_agent(agent), agent, true)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
}

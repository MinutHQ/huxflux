use crate::support::{
    activity, as_agent, end, hub, load, message_state, ready_agent, say, send, start, working_agent,
};
use huxflux_agents::{Activity, Delivery, agents_in_list, archive_agent, is_active, tell_agent};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller::{Agent, User};
use huxflux_protocol::{Outcome, STOP_TURN, StopTurn};
use huxflux_testkit::Hub;

async fn archive(hub: &Hub, id: AgentId) {
    hub.write(move |tx| archive_agent(tx, User, id)).await.unwrap();
}

async fn listed(hub: &Hub, archived: bool) -> Vec<AgentId> {
    let list = hub.read(move |connection| agents_in_list(connection, archived)).await;
    list.into_iter().map(|agent| agent.id).collect()
}

#[tokio::test]
async fn it_stops_what_runs_and_starts_nothing_from_the_queue() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let second = say(&hub, agent, "second").await;
    archive(&hub, agent).await;
    let (_, stop) = runner.expect::<StopTurn>(STOP_TURN).await;
    assert_eq!(stop.turn, turn);
    end(&mut runner, turn, Outcome::Stopped).await;
    assert!(runner.pending().await.is_empty(), "the queue waits");
    assert_eq!(activity(&hub, agent).await, Activity::Idle);
    assert_eq!(message_state(&hub, second).await, "waiting");
}

#[tokio::test]
async fn it_moves_to_a_list_of_its_own_and_counts_as_gone() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    assert_eq!((listed(&hub, false).await, listed(&hub, true).await), (vec![agent], vec![]));
    archive(&hub, agent).await;
    archive(&hub, agent).await;
    assert_eq!((listed(&hub, false).await, listed(&hub, true).await), (vec![], vec![agent]));
    assert!(load(&hub, agent).await.archived_at_ms.is_some());
    assert!(!hub.read(move |connection| is_active(connection, agent)).await);
    let told = hub.write(move |tx| tell_agent(tx, agent, "pull:1".into(), "news".into())).await;
    assert_eq!(told.unwrap(), None, "news doesn't wake it");
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "agent.archived").count(), 1);
}

#[tokio::test]
async fn a_message_from_the_user_brings_it_back() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    archive(&hub, agent).await;
    say(&hub, agent, "one more thing").await;
    start(&mut runner, "one more thing").await;
    assert_eq!(load(&hub, agent).await.archived_at_ms, None);
}

#[tokio::test]
async fn only_the_user_archives_and_others_cannot_write_to_it() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let by_agent = hub.write(move |tx| archive_agent(tx, as_agent(agent), agent)).await;
    assert_eq!(by_agent.unwrap_err().code(), "user_only");
    let unknown = hub.write(|tx| archive_agent(tx, User, AgentId::generate())).await;
    assert_eq!(unknown.unwrap_err().code(), "agent_not_found");

    let Agent(leader) = crate::support::lead(&hub, agent).await else { panic!("not an agent") };
    let machine = load(&hub, agent).await.machine;
    let worker = crate::support::create(&hub, Agent(leader), machine).await;
    archive(&hub, worker).await;
    let refused = send(&hub, Agent(leader), worker, "go on", Delivery::NextTurn).await;
    assert_eq!(refused.unwrap_err().code(), "agent_archived");
    archive(&hub, agent).await;
    assert_eq!(listed(&hub, true).await.len(), 2);
}

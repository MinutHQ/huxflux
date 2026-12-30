//! From the user's choice to what the machine is told.

use crate::support::{create, hub, lead, new_agent, prepare, ready_agent, say};
use huxflux_agents::{NewAgent, NewCopy, access, copy_agent, create_agent, reach};
use huxflux_policy::{Attempted, Caller, Scope};
use huxflux_profiles::{Access, set_access};
use huxflux_protocol::{
    ISOLATION, Isolation, IsolationWay, KnownIsolation, Limits, Network, START_TURN, StartTurn,
};
use huxflux_testkit::Hub;

const AS_YOU: Access = Access { isolation: Isolation::AsYou, profile: None };
const SANDBOX: Access = Access { isolation: Isolation::LocalSandbox, profile: None };

async fn choose(hub: &Hub, scope: Scope, access: Access) {
    hub.write(move |tx| set_access(tx, Caller::User, scope, Some(access))).await.unwrap();
}

#[tokio::test]
async fn every_turn_starts_with_what_applies_then() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "one").await;
    let (_, first) = runner.expect::<StartTurn>(START_TURN).await;
    assert_eq!(first.limits.isolation, Isolation::Restricted, "without any choice");
    assert!(matches!(first.limits.network, Network::Hosts(hosts) if !hosts.is_empty()));

    choose(&hub, Scope::Agent(agent), AS_YOU).await;
    assert_eq!(hub.read(move |connection| reach(connection, agent)).await, Limits::as_you());
    let about = hub.read(move |connection| access(connection, agent)).await;
    assert_eq!((about.chosen, about.applies), (Some(AS_YOU), AS_YOU));
    assert!(about.meaning[0].contains("everything that you can"));
}

#[tokio::test]
async fn a_worker_never_gets_more_than_its_leader_has() {
    let hub = hub();
    let machine = hub.pair().await;
    let leader = create(&hub, Caller::User, machine).await;
    let caller = lead(&hub, leader).await;
    let more = NewAgent { access: Some(AS_YOU), ..new_agent(machine, "more") };
    let refused = hub.write(move |tx| create_agent(tx, caller, more)).await.unwrap_err();
    assert_eq!(refused.code(), "more_access");

    choose(&hub, Scope::Default, AS_YOU).await;
    choose(&hub, Scope::Agent(leader), SANDBOX).await;
    let worker = create(&hub, caller, machine).await;
    let limits = hub.read(move |connection| reach(connection, worker)).await;
    assert_eq!(limits.isolation, Isolation::LocalSandbox);
}

#[tokio::test]
async fn a_machine_that_can_not_limit_agents_gets_none() {
    let hub = hub();
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let problem = Some("Install bubblewrap.".to_owned());
    let ways = vec![IsolationWay { isolation: Isolation::Restricted, problem }];
    runner.say(ISOLATION, &KnownIsolation { ways }).await;
    let new = new_agent(machine, "worker");
    let refused = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap_err();
    assert_eq!((refused.code(), refused.to_string().contains("Install")), ("limits_unavailable", true));

    let new = NewAgent { access: Some(AS_YOU), ..new_agent(machine, "worker") };
    let started = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
    assert!(matches!(started, Attempted::Done(_)));
    prepare(&mut runner).await;
}

#[tokio::test]
async fn a_copy_has_the_limits_of_the_original() {
    let hub = hub();
    let machine = hub.pair().await;
    let agent = create(&hub, Caller::User, machine).await;
    choose(&hub, Scope::Default, AS_YOU).await;
    choose(&hub, Scope::Agent(agent), SANDBOX).await;
    let new = || NewCopy { before: None, files: false, name: None };
    let copied = hub.write(move |tx| copy_agent(tx, Caller::User, agent, new())).await.unwrap();
    let limits = hub.read(move |connection| reach(connection, copied)).await;
    assert_eq!(limits.isolation, Isolation::LocalSandbox);

    let mut runner = hub.connect(machine).await;
    let ways = vec![IsolationWay { isolation: Isolation::LocalSandbox, problem: Some("No Docker.".into()) }];
    runner.say(ISOLATION, &KnownIsolation { ways }).await;
    let refused = hub.write(move |tx| copy_agent(tx, Caller::User, agent, new())).await.unwrap_err();
    assert_eq!(refused.code(), "limits_unavailable");
}

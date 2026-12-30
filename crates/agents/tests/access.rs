//! From the user's choice to what the machine is told.

use crate::support::{create, hub, lead, new_agent, prepare, ready_agent, say};
use huxflux_agents::{NewAgent, NewCopy, access, copy_agent, create_agent, machine_routes, reach};
use huxflux_policy::{Attempted, Caller, Scope};
use huxflux_profiles::{
    Access, CredentialContent, NewCredential, ProfileContent, SentAs, create_credential, create_profile,
    set_access,
};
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

#[tokio::test]
async fn a_machine_gets_a_credential_only_while_its_agents_may_use_it() {
    let hub = hub();
    let (machine, token) = hub.pair_with_token().await;
    let (_, other) = hub.pair_with_token().await;
    let agent = create(&hub, Caller::User, machine).await;
    let hosts = vec!["api.example.com".parse().unwrap()];
    let content =
        CredentialContent { name: "A".into(), hosts, sent_as: SentAs::Bearer, variables: Vec::new() };
    let new = NewCredential { content, secret: Some("s3cret".into()) };
    let id = hub.write(move |tx| create_credential(tx, Caller::User, new)).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = machine_routes().with_state(huxflux_web::Web::new(hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let get = async |token: &str| {
        let client = huxflux_testkit::Client::new(&url, Some(token.into()));
        let path = format!("/v1/credentials/{id}/header");
        client.send(reqwest::Method::GET, &path, &serde_json::Value::Null).await
    };
    assert_eq!(get(&token).await.0, 403, "nobody has it");

    let profile = ProfileContent { name: "A".into(), credentials: vec![id], ..ProfileContent::default() };
    let profile = hub.write(move |tx| create_profile(tx, Caller::User, profile)).await.unwrap();
    choose(&hub, Scope::Agent(agent), Access { isolation: Isolation::Restricted, profile: Some(profile) })
        .await;
    let (status, header) = get(&token).await;
    assert_eq!((status.as_u16(), &header["value"]), (200, &serde_json::json!("Bearer s3cret")));
    assert_eq!((get(&other).await.0.as_u16(), get("wrong").await.0.as_u16()), (403, 401));

    // Without limits there is no proxy that could add it.
    choose(&hub, Scope::Agent(agent), Access { isolation: Isolation::AsYou, profile: Some(profile) }).await;
    assert_eq!(get(&token).await.0, 403);
}

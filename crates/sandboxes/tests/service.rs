//! What the service does when something changes that nobody asked it about.

use huxflux_kernel::MachineId;
use huxflux_machines::authenticate;
use huxflux_policy::Caller;
use huxflux_profiles::{
    CredentialContent, GivenTo, NewCredential, ProfileContent, SentAs, create_credential, give_credential,
    remove_profile, update_profile,
};
use huxflux_protocol::{Isolation, Network};
use huxflux_sandboxes::run_sandbox;
use huxflux_store::Tx;

use crate::support::World;

#[tokio::test]
async fn its_runner_gets_a_token_that_only_the_sandbox_knows() {
    let world = World::new();
    world.serve();
    world.create(None).await;
    let machine = world.until(|all| all[0].is_running).await[0].machine;
    let blueprint = world.kind.last();
    assert_eq!(blueprint.limits.isolation, Isolation::LocalSandbox);
    let token = blueprint.token.unwrap();
    let known = world.hub.read(move |connection| authenticate(connection, token.reveal())).await;
    assert_eq!(known.id, machine);
}

#[tokio::test]
async fn one_that_ran_while_the_hub_was_away_goes_on_with_its_limits() {
    let world = World::new();
    let id = world.create(None).await;
    world.kind.make(id, true);
    world.serve();
    world.until(|all| all[0].is_running).await;
    assert_eq!(world.kind.asked(), ["start again"], "not a new one, which would end its work");
}

#[tokio::test]
async fn a_change_of_its_profile_applies_at_once() {
    let world = World::new();
    let profile = world.profile(Network::Everything).await;
    world.serve();
    world.create(Some(profile)).await;
    world.until(|all| all[0].is_running).await;
    world.kind.asked();
    let content = ProfileContent { name: "Own".into(), network: Network::Nothing, ..Default::default() };
    world.hub.write(move |tx| update_profile(tx, Caller::User, profile, content)).await.unwrap();
    world.until_asked(&["start again"]).await;
    assert_eq!(world.kind.last().limits.network, Network::Nothing);
}

#[tokio::test]
async fn without_its_profile_it_stops_instead_of_getting_another_one() {
    let world = World::new();
    let profile = world.profile(Network::Nothing).await;
    world.serve();
    let id = world.create(Some(profile)).await;
    world.until(|all| all[0].is_running).await;
    world.hub.write(move |tx| remove_profile(tx, Caller::User, profile)).await.unwrap();
    world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, true)).await.unwrap();
    let all = world.until(|all| !all[0].is_running && all[0].problem.is_some()).await;
    assert!(all[0].problem.as_ref().unwrap().contains("no such profile"), "{all:?}");
}

#[tokio::test]
async fn the_user_sees_why_it_does_not_start() {
    let world = World::new();
    world.kind.fail(Some("no space"));
    world.serve();
    let id = world.create(None).await;
    let all = world.until(|all| all[0].problem.is_some()).await;
    assert_eq!((all[0].problem.as_deref(), all[0].is_running), (Some("no space"), false));
    world.kind.fail(None);
    world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, true)).await.unwrap();
    assert_eq!(world.until(|all| all[0].is_running).await[0].problem, None);
}

async fn give(world: &World, machine: MachineId) {
    let content = CredentialContent {
        name: "Given".into(),
        hosts: vec!["api.example.com".parse().unwrap()],
        sent_as: SentAs::Bearer,
        variables: Vec::new(),
    };
    let new = NewCredential { content, secret: Some("x".into()) };
    let work = move |tx: &mut Tx<'_>| {
        let id = create_credential(tx, Caller::User, new)?;
        give_credential(tx, Caller::User, id, GivenTo::Machine(machine))
    };
    world.hub.write(work).await.unwrap();
}

#[tokio::test]
async fn a_credential_that_the_user_gives_arrives_while_it_runs() {
    let world = World::new();
    world.serve();
    world.create(None).await;
    let machine = world.until(|all| all[0].is_running).await[0].machine;
    world.kind.asked();
    give(&world, machine).await;
    world.until_asked(&["start again"]).await;
    let blueprint = world.kind.last();
    assert_eq!(blueprint.limits.credentials[0].name, "Given");
    assert_eq!(blueprint.credentials[0].1.value, "Bearer x", "for the hub's own proxy");
}

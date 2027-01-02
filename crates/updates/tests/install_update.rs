use huxflux_agents::{NewAgent, NewMessage, create_agent, send_message};
use huxflux_kernel::AgentId;
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_protocol::{
    PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, UpdateStep, WorkspacePrepared,
};
use huxflux_testkit::Runner;
use huxflux_updates::{Automatic, InstallUpdate, When, install_update};

use serde_json::json;

use crate::support::{HOUR, World};

/// Works until the end of the test.
async fn busy_agent(world: &World) -> Runner {
    let machine = world.hub.pair().await;
    let new: NewAgent =
        serde_json::from_value(json!({ "name": "worker", "harness": "fake", "machine": machine })).unwrap();
    let agent = world.hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
    let Attempted::Done(agent) = agent else { panic!("the user may do that") };
    let mut runner = world.hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    let message: NewMessage = serde_json::from_value(json!({ "text": "work" })).unwrap();
    world.hub.write(move |tx| send_message(tx, Caller::User, agent, message)).await.unwrap();
    runner.expect::<StartTurn>(START_TURN).await;
    runner
}

#[tokio::test]
async fn now_does_not_wait_for_agents_and_idle_does() {
    let mut world = World::new().await;
    world.change(None, Some(Automatic::Look)).await;
    world.publish("stable", "1.1.0");
    world.pass().await;
    let _agent = busy_agent(&world).await;
    world.install("1.1.0", When::Idle).await.unwrap();
    world.pass().await;
    assert_eq!(world.state().await.step, Some(UpdateStep::Waiting { agents: 1, programs: 0 }));
    assert_eq!(world.orders(), [""; 0]);
    world.install("1.1.0", When::Now).await.unwrap();
    world.pass().await;
    assert_eq!(world.state().await.step, Some(UpdateStep::Starting));
    assert_eq!(world.orders(), ["switch 1.1.0"]);
    assert!(world.programs.program(&"1.1.0".parse().unwrap()).exists());
}

/// A hub where somebody always works would never change.
#[tokio::test]
async fn by_itself_it_waits_a_day_for_agents() {
    let mut world = World::new().await;
    let _agent = busy_agent(&world).await;
    world.publish("stable", "1.1.0");
    world.pass().await;
    assert_eq!(world.orders(), [""; 0]);
    world.clock.advance(24 * HOUR);
    world.pass().await;
    assert_eq!(world.orders(), ["switch 1.1.0"]);
}

#[tokio::test]
async fn a_version_that_did_not_work_is_only_tried_again_if_the_user_asks() {
    let mut world = World::new().await;
    world.publish("stable", "1.1.0");
    world.went_back("1.1.0").await;
    world.pass().await;
    assert_eq!(world.orders(), [""; 0]);
    assert_eq!(world.state().await.last.unwrap().problem.as_deref(), Some("It didn't work."));
    world.clock.advance(HOUR);
    world.install("1.1.0", When::Now).await.unwrap();
    world.pass().await;
    assert_eq!(world.orders(), ["switch 1.1.0"]);
    world.clock.advance(HOUR);
    world.went_back("1.1.0").await;
    world.pass().await;
    assert_eq!(world.orders(), [""; 0], "it was tried once for the user");
    assert_eq!(world.state().await.wanted, None);
    world.publish("stable", "1.1.1");
    world.clock.advance(6 * HOUR);
    world.pass().await;
    assert_eq!(world.orders(), ["switch 1.1.1"]);
}

#[tokio::test]
async fn what_fails_is_said_and_not_tried_again_and_again() {
    let mut world = World::new().await;
    world.change(None, Some(Automatic::Look)).await;
    world.releases.publish("stable", "1.1.0", &[("huxflux", b"#!/bin/sh\nexit 1\n"), ("hux", b"")]);
    world.pass().await;
    world.install("1.1.0", When::Now).await.unwrap();
    world.pass().await;
    let state = world.state().await;
    assert!(state.problem.unwrap().contains("doesn't run on this computer"));
    assert_eq!((state.wanted, state.step), (None, None));
    assert_eq!(world.orders(), [""; 0]);

    world.install("1.1.0", When::Now).await.unwrap();
    let before = world.told().await;
    world.pass().await;
    assert_eq!(world.state().await.wanted, None);
    assert!(world.told().await > before, "clients hear that it failed again");
}

/// The user saw another version when they asked.
#[tokio::test]
async fn a_wish_ends_when_a_newer_version_is_found() {
    let mut world = World::new().await;
    world.change(None, Some(Automatic::Look)).await;
    world.publish("stable", "1.1.0");
    world.pass().await;
    let _agent = busy_agent(&world).await;
    world.install("1.1.0", When::Idle).await.unwrap();
    world.pass().await;
    world.publish("stable", "1.2.0");
    world.clock.advance(6 * HOUR);
    world.pass().await;
    let state = world.state().await;
    assert_eq!((state.wanted, state.step), (None, None));
    assert_eq!(state.available.unwrap().version, "1.2.0");
}

#[tokio::test]
async fn only_the_user_installs_and_only_what_they_saw() {
    let mut world = World::new().await;
    world.change(None, Some(Automatic::Look)).await;
    world.publish("stable", "1.1.0");
    world.pass().await;
    let code = async |version| world.install(version, When::Now).await.unwrap_err().code();
    assert_eq!(code("1.0.9").await, "another_version");
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let (updates, new) = (world.updates.clone(), InstallUpdate { version: "1.1.0".into(), when: When::Now });
    assert!(world.hub.write(move |tx| install_update(tx, agent, &updates, new)).await.is_err());

    let mut own = World::with(Some("You made this Huxflux yourself.")).await;
    own.publish("stable", "1.1.0");
    own.pass().await;
    assert!(own.state().await.available.is_some(), "the user still hears of it");
    assert_eq!(own.orders(), [""; 0]);
    assert_eq!(own.install("1.1.0", When::Now).await.unwrap_err().code(), "cannot_update");
}

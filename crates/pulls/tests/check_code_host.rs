use crate::support::{MINUTE, World, open};
use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{HostErrorKind, check_code_host, signed_out};

const HOST: &str = "code.example";

async fn check(world: &World) -> Result<(), &'static str> {
    world.hub.write(|tx| check_code_host(tx, Caller::User, HOST)).await.map_err(|error| error.code())
}

async fn working() -> World {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(10 * MINUTE).await;
    world.host.requests();
    world
}

#[tokio::test]
async fn after_signing_in_nobody_has_to_wait() {
    let world = working().await;
    world.host.fail(&[HostErrorKind::NotSignedIn; 3]);
    world.pass(5 * MINUTE).await;
    assert_eq!(world.hub.read(signed_out).await.len(), 1);
    world.host.requests();
    world.settle().await;
    assert_eq!(world.host.requests(), [""; 0], "it waits");

    check(&world).await.unwrap();
    world.settle().await;
    assert_ne!(world.host.requests(), [""; 0]);
    assert_eq!(world.hub.read(signed_out).await, []);
}

#[tokio::test]
async fn a_problem_that_stays_is_told_again() {
    let world = working().await;
    world.host.fail(&[HostErrorKind::NotSignedIn; 9]);
    world.pass(5 * MINUTE).await;
    let topic = format!("code-host:{HOST}");
    let before = world.hub.events_about(&topic).await.len();
    check(&world).await.unwrap();
    world.settle().await;
    assert_eq!(world.hub.events_about(&topic).await.len(), before + 2, "that it is asked, and the answer");
    assert_eq!(world.hub.read(signed_out).await.len(), 1);
}

#[tokio::test]
async fn a_repository_that_was_refused_is_asked_again_too() {
    let world = working().await;
    world.host.break_repository("me/app", Some(HostErrorKind::NotAllowed));
    world.pass(30 * MINUTE).await;
    world.host.break_repository("me/app", None);
    world.host.requests();
    world.settle().await;
    assert_eq!(world.host.requests(), [""; 0]);
    check(&world).await.unwrap();
    world.settle().await;
    assert_ne!(world.host.requests(), [""; 0]);
}

#[tokio::test]
async fn a_host_that_asked_to_wait_is_left_alone() {
    let world = working().await;
    world.host.fail(&[HostErrorKind::RateLimited { until_ms: Some(world.now_ms() + 60 * 60_000) }]);
    world.pass(10 * MINUTE).await;
    world.host.requests();
    assert_eq!(check(&world).await, Err("host_asked_to_wait"));
    world.settle().await;
    assert_eq!(world.host.requests(), [""; 0]);
}

#[tokio::test]
async fn only_the_user_can() {
    let world = World::new().await;
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let refused = world.hub.write(move |tx| check_code_host(tx, agent, HOST)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
}

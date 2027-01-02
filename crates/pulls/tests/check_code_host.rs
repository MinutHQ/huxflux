use crate::support::{MINUTE, World, open};
use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{HostErrorKind, check_code_host, host_states, signed_out};

const HOST: &str = "code.example";

async fn check(world: &World) -> Result<(), &'static str> {
    world.hub.write(|tx| check_code_host(tx, Caller::User, HOST)).await.map_err(|error| error.code())
}

async fn is_checking(world: &World) -> bool {
    let hosts = world.hosts();
    world
        .hub
        .read(move |connection| host_states(connection, &hosts))
        .await
        .iter()
        .any(|host| host.is_checking)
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
async fn it_does_not_wait_for_the_share_of_the_background() {
    let world = working().await;
    world.host.use_up(900);
    world.pass(10 * MINUTE).await;
    world.host.use_up(90);
    world.pass(5 * MINUTE).await;
    world.host.requests();
    world.pass(15 * MINUTE).await;
    assert_eq!(world.host.requests(), [""; 0], "little is left, so the background waits");
    check(&world).await.unwrap();
    assert!(is_checking(&world).await);
    world.settle().await;
    assert_eq!(world.host.requests().len(), 1);
    assert!(!is_checking(&world).await);
    world.settle().await;
    assert_eq!(world.host.requests(), [""; 0], "only once");
}

#[tokio::test]
async fn the_answer_is_always_told() {
    let world = working().await;
    let topic = format!("code-host:{HOST}");
    let told = async || world.hub.events_about(&topic).await.len();
    for kind in [None, Some(HostErrorKind::NotAllowed), Some(HostErrorKind::NotAllowed)] {
        world.host.break_repository("me/app", kind);
        let before = told().await;
        check(&world).await.unwrap();
        world.settle().await;
        assert_eq!(told().await, before + 2, "{kind:?}");
        assert!(!is_checking(&world).await);
    }
    let empty = World::new().await;
    check(&empty).await.unwrap();
    assert!(!is_checking(&empty).await, "there is nothing to ask");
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

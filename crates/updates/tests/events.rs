//! What clients hear, so that none has to ask again and again.

use huxflux_releases::{Attempt, Outcome};
use huxflux_updates::{Automatic, When};

use crate::support::World;

#[tokio::test]
async fn a_new_version_is_told() {
    let mut world = World::new().await;
    world.change(None, Some(Automatic::Look)).await;
    world.publish("stable", "1.1.0");
    let before = world.told().await;
    world.pass().await;
    assert!(world.state().await.available.is_some());
    assert!(world.told().await > before);
    let before = world.told().await;
    world.pass().await;
    assert_eq!(world.told().await, before, "nothing is new");
}

/// The process around the hub knows it only after a while.
#[tokio::test]
async fn how_an_update_went_is_told() {
    let mut world = World::new().await;
    let attempt = Attempt { from: "0.9.0".parse().unwrap(), to: "1.0.0".parse().unwrap() };
    world.programs.begin(&attempt).await.unwrap();
    let soon = world.pass().await;
    assert!(soon.as_secs() <= 3, "it looks again soon: {soon:?}");
    let before = world.told().await;
    let outcome = Outcome { attempt, at: world.clock.now(), problem: None };
    world.programs.end(&outcome).await.unwrap();
    let rest = world.pass().await;
    assert!(world.told().await > before);
    assert!(rest > soon);
}

#[tokio::test]
async fn what_the_user_wanted_is_done_once_everything_has_it() {
    let mut world = World::new().await;
    world.change(None, Some(Automatic::Look)).await;
    world.publish("stable", "1.0.0");
    world.pass().await;
    world.install("1.0.0", When::Now).await.unwrap();
    world.pass().await;
    assert_eq!(world.state().await.wanted, None);
}

#[tokio::test]
async fn a_hub_without_a_place_to_look_says_so_before() {
    assert_eq!(World::new().await.state().await.cannot_look, None);
    let without = World::without_a_source().await;
    assert!(without.state().await.cannot_look.is_some());
}

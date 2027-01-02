//! What happens if a service that keeps files fails to.

use huxflux_policy::Caller;
use huxflux_sandboxes::{FILES_LOST, Stage, run_sandbox};
use huxflux_store::Tx;

use crate::support::World;

async fn running() -> World {
    let world = World::cloud();
    world.kind.keep_files();
    world.serve();
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.kind.asked();
    world
}

async fn run(world: &World, is_wanted: bool) {
    let id = world.all().await[0].id;
    let write = move |tx: &mut Tx<'_>| run_sandbox(tx, Caller::User, id, is_wanted);
    world.hub.write(write).await.unwrap();
}

#[tokio::test]
async fn lost_files_are_told_and_everything_goes_on() {
    let world = running().await;
    world.kind.fail_after(Some(FILES_LOST));
    run(&world, false).await;
    let one = world.until(|all| !all[0].is_running).await.remove(0);
    assert_eq!((one.stage, one.problem), (Stage::Usual, None));
    assert!(one.at_risk.unwrap().contains("since its last stop are lost. Gone."));
    world.look().await;
    run(&world, true).await;
    let one = world.until(|all| all[0].is_running && all[0].at_risk.is_some()).await.remove(0);
    assert_eq!(one.problem, None, "it runs");
    assert_eq!(
        world.kind.asked(),
        ["look", "copy", "stop", "leave", "start new", "leave"],
        "each of it once"
    );
}

/// It can have ended while the service still saves its files, and then nothing else would ask for them again.
#[tokio::test]
async fn a_stop_that_failed_is_asked_for_until_it_works() {
    let world = running().await;
    world.kind.fail_after(Some("busy"));
    run(&world, false).await;
    world.until(|all| all[0].problem.is_some()).await;
    world.look().await;
    world.until(|all| all[0].problem.as_deref() == Some("Gone.")).await;
    world.kind.fail_after(None);
    world.look().await;
    world.until(|all| !all[0].is_running && all[0].problem.is_none()).await;
    let asked = world.kind.asked();
    assert!(asked.iter().filter(|what| *what == "stop").count() >= 2, "{asked:?}");
    assert_eq!(asked.iter().filter(|what| *what == "look").count(), 1, "nobody can look at what has ended");
    world.look().await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(world.kind.asked(), [""; 0]);
}

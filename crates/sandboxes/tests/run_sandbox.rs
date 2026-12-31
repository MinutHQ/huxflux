use huxflux_kernel::SandboxId;
use huxflux_policy::Caller;
use huxflux_sandboxes::run_sandbox;

use crate::support::World;

#[tokio::test]
async fn the_user_stops_it_and_starts_it_again() {
    let world = World::new();
    world.serve();
    let id = world.create(None).await;
    world.until(|all| all[0].is_running).await;
    for (is_wanted, asked) in [(false, vec!["look", "stop"]), (true, vec!["start new"])] {
        world.kind.asked();
        world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, is_wanted)).await.unwrap();
        world.until(|all| all[0].is_running == is_wanted).await;
        assert_eq!(world.kind.asked(), asked);
    }
    let missing = SandboxId::generate();
    let error = world.hub.write(move |tx| run_sandbox(tx, Caller::User, missing, true)).await.unwrap_err();
    assert_eq!(error.code(), "sandbox_not_found");
}

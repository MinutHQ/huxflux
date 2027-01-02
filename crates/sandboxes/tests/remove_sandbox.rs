use huxflux_machines::{machines, remove_machine};
use huxflux_policy::Caller;
use huxflux_sandboxes::{remove_sandbox, unknown_sandboxes};

use crate::support::World;

#[tokio::test]
async fn its_machine_and_its_files_go_too() {
    let world = World::new();
    world.serve();
    let id = world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.kind.asked();
    for _ in 0..2 {
        world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, false)).await.unwrap();
    }
    world.until(<[_]>::is_empty).await;
    assert_eq!(world.hub.read(machines).await, []);
    assert_eq!(world.kind.asked(), ["remove"], "nothing is saved or holds it up");
}

#[tokio::test]
async fn it_can_be_removed_after_its_machine() {
    let world = World::new();
    world.serve();
    let id = world.create(None).await;
    let machine = world.all().await[0].machine;
    world.hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, false)).await.unwrap();
    world.until(<[_]>::is_empty).await;
}

#[tokio::test]
async fn one_that_is_listed_again_after_its_delete_goes_without_a_question() {
    let world = World::new();
    world.serve();
    let id = world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, false)).await.unwrap();
    world.until(<[_]>::is_empty).await;
    world.kind.asked();
    world.kind.make(id, true);
    world.look().await;
    world.until_asked(&["remove"]).await;
    assert_eq!(world.hub.read(unknown_sandboxes).await, []);
}

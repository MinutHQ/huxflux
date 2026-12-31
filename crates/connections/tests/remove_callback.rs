use crate::support::{Receiver, World, connect, rights};
use huxflux_connections::remove_callback;

#[tokio::test]
async fn an_address_that_was_removed_is_not_called() {
    let mut world = World::new().await;
    let mut receiver = Receiver::new(&world).await;
    let (id, turn) = world.working("Go").await;
    for one in ["a", "b"] {
        receiver.add(&world, id, one).await;
    }
    let me = world.me;
    let (other, _) = connect(&world.hub, rights(world.machine)).await;
    let foreign = world.run(move |tx| remove_callback(tx, other, id, "b")).await;
    assert_eq!(foreign, Err("request_not_found"));
    for _ in 0..2 {
        world.run(move |tx| remove_callback(tx, me, id, "a")).await.unwrap();
    }
    world.finish(turn, "Done").await;
    world.refresh().await;
    world.call().await;
    assert_eq!(receiver.paths(), ["/hooks/b"]);
}

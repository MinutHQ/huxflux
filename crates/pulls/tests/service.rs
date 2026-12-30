//! The queue as it runs in the hub, in real time.

use std::time::Duration;

use crate::support::{Worker, World, open};
use huxflux_kernel::Supervisor;
use huxflux_pulls::PullsService;
use tokio::{sync::oneshot, time::timeout};

async fn until_found(world: &World, worker: Worker, numbers: &[u64]) {
    let mut events = world.hub.store.subscribe();
    let waiting = async {
        while world.numbers(worker).await != numbers {
            events.recv().await.unwrap();
        }
    };
    timeout(Duration::from_secs(20), waiting).await.unwrap();
}

#[tokio::test]
async fn it_asks_as_soon_as_something_was_published_and_stops_with_the_hub() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.host.put(open(2, "b", "2", &world.clock));
    world.publish(worker, "a", "1").await;
    let service = PullsService { store: world.hub.store.clone(), hosts: world.hosts() };
    let (stop, stopped) = oneshot::channel::<()>();
    let running = Supervisor::new(Duration::from_secs(5)).with(service).run(async {
        stopped.await.ok();
    });
    let running = tokio::spawn(running);
    until_found(&world, worker, &[1]).await;
    world.publish(worker, "b", "2").await;
    until_found(&world, worker, &[1, 2]).await;
    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), running).await.unwrap().unwrap().unwrap();
}

//! The service as it runs in the hub, in real time.

use std::time::Duration;

use crate::support::{MOMENT, User, World};
use huxflux_kernel::Supervisor;
use huxflux_notifications::{NotificationsService, test_device};
use tokio::{sync::oneshot, time::timeout};

#[tokio::test]
async fn it_sends_when_something_happens_and_when_time_has_passed_and_stops_with_the_hub() {
    let mut world = World::new().await;
    let phone = world.phone("one").await;
    let (store, ways, lookers) = (world.hub.store.clone(), world.ways.clone(), world.lookers.clone());
    let service = NotificationsService { store, ways, lookers };
    let (stop, stopped) = oneshot::channel::<()>();
    let running = Supervisor::new(MOMENT).with(service).run(async {
        stopped.await.ok();
    });
    let running = tokio::spawn(running);
    world.run(move |tx| test_device(tx, User, phone)).await;
    let soon = Duration::from_secs(20);
    timeout(soon, world.phones.arrived.notified()).await.unwrap();
    let ann = world.worker("ann").await;
    world.asks(ann, "Which?").await;
    // Its clock stands still, so it needs this to notice the time.
    world.clock.advance(MOMENT);
    world.run(move |tx| test_device(tx, User, phone)).await;
    timeout(soon, world.phones.arrived.notified()).await.unwrap();
    stop.send(()).unwrap();
    timeout(soon, running).await.unwrap().unwrap().unwrap();
}

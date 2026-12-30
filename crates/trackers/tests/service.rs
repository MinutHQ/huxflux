//! The queue as it runs in the hub, in real time.

use std::time::Duration;

use crate::support::{World, named};
use huxflux_kernel::Supervisor;
use huxflux_trackers::TrackersService;
use tokio::{sync::oneshot, time::timeout};

#[tokio::test]
async fn it_works_as_soon_as_something_happens_and_stops_with_the_hub() {
    let world = World::new().await;
    let (stop, stopped) = oneshot::channel::<()>();
    let service = Supervisor::new(Duration::from_secs(5)).with(TrackersService(world.queue.clone()));
    let running = tokio::spawn(service.run(async {
        stopped.await.ok();
    }));
    let mut events = world.hub.store.subscribe();
    let until_read = async {
        while world.connection().await.person.is_none() {
            events.recv().await.unwrap();
        }
        let id = world.add(named("WEB-1")).await.unwrap();
        while world.task(id).await.task.title != "Issue 1" {
            events.recv().await.unwrap();
        }
        world.run(move |tx| huxflux_tasks::finish_task(tx, crate::support::User, id)).await.unwrap();
        while world.own.progress("id-1") != huxflux_tasks::Progress::Done {
            events.recv().await.unwrap();
        }
    };
    timeout(Duration::from_secs(20), until_read).await.unwrap();
    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), running).await.unwrap().unwrap().unwrap();
}

//! The queue as it runs in the hub, in real time.

use std::{sync::Arc, time::Duration};

use crate::support::{Host, Worker, World, open};
use huxflux_kernel::Supervisor;
use huxflux_pulls::{CodeHost, CodeHosts, PullsService};
use tokio::{
    sync::{oneshot, watch},
    time::timeout,
};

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

#[tokio::test]
async fn work_from_before_the_hub_knew_its_code_host_is_asked_about() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish_at(worker, "https://other.example/me/app.git", Some("a"), "1").await;
    let other = Arc::new(Host::at("other.example", world.clock.clone()));
    other.put(open(1, "a", "1", &world.clock));
    let hosts = CodeHosts::new(vec![other]);
    let service = PullsService { store: world.hub.store.clone(), hosts };
    let running = Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending());
    tokio::select! {
        ended = running => panic!("{ended:?}"),
        () = until_found(&world, worker, &[1]) => {}
    }
}

#[tokio::test]
async fn a_code_host_can_come_and_go_while_the_hub_runs() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    let clock = world.clock.clone();
    let host = |name| Arc::new(Host::at(name, clock.clone()));
    let (first, second) = (host("one.example"), host("two.example"));
    first.put(open(1, "a", "1", &world.clock));
    second.put(open(2, "a", "2", &world.clock));
    world.publish_at(worker, "https://one.example/me/app.git", Some("a"), "1").await;
    let (added, more) = watch::channel::<Vec<Arc<dyn CodeHost>>>(Vec::new());
    let hosts = CodeHosts::new(vec![world.host.clone()]).with_added(more);
    let service = PullsService { store: world.hub.store.clone(), hosts };
    let running = Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending());
    let running = tokio::spawn(running);

    added.send_replace(vec![first.clone()]);
    until_found(&world, worker, &[1]).await;
    // This world's listener doesn't know these hosts, so the work is found when the list changes.
    world.publish_at(worker, "https://two.example/me/app.git", Some("a"), "2").await;
    added.send_replace(vec![second.clone()]);
    until_found(&world, worker, &[1, 2]).await;
    first.requests();
    first.put(open(3, "b", "3", &world.clock));
    let third = host("three.example");
    third.put(open(4, "b", "4", &world.clock));
    world.publish_at(worker, "https://one.example/me/app.git", Some("b"), "3").await;
    world.publish_at(worker, "https://three.example/me/app.git", Some("b"), "4").await;
    added.send_replace(vec![second, third]);
    until_found(&world, worker, &[1, 2, 4]).await;
    assert_eq!(first.requests().len(), 0, "nobody asks one that is gone");
    assert!(!running.is_finished());
}

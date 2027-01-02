use std::time::Duration;

use huxflux_kernel::{Service, TaskId};
use huxflux_placement::PlacementService;
use huxflux_policy::Caller::User;
use huxflux_tasks::{NewTask, RepositoryChoice, Task, create_task, task, undecided};
use tokio_util::sync::CancellationToken;

use crate::support::{Hub, hub};

async fn create(hub: &Hub, title: &str) -> TaskId {
    let new = NewTask { title: title.into(), choose_repository: true, ..NewTask::default() };
    hub.inner.write(move |tx| create_task(tx, User, new)).await.unwrap()
}

/// Returns once no task waits any more.
async fn settled(hub: &Hub) {
    let mut events = hub.inner.store.subscribe();
    let all = async {
        while !hub.inner.read(undecided).await.is_empty() {
            events.recv().await.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(10), all).await.unwrap();
}

async fn load(hub: &Hub, id: TaskId) -> Task {
    hub.inner.read(move |connection| task(connection, id)).await.task
}

#[tokio::test]
async fn tasks_from_before_and_new_ones_get_a_place() {
    let hub = hub();
    let (web, _) = (hub.repository("web").await, hub.repository("api").await);
    let before = create(&hub, "Fix web").await;
    let service = PlacementService { store: hub.inner.store.clone(), deciders: hub.deciders.clone() };
    let stop = CancellationToken::new();
    let running = tokio::spawn(Box::new(service).run(stop.clone()));
    settled(&hub).await;
    let after = create(&hub, "It is slow").await;
    settled(&hub).await;
    assert_eq!(load(&hub, before).await.repository, Some(web));
    let task = load(&hub, after).await;
    assert!(matches!(task.repository_choice, Some(RepositoryChoice::Ask { .. })), "{task:?}");
    stop.cancel();
    running.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_decider_that_is_off_holds_up_only_one_task() {
    let hub = hub();
    hub.repository("web").await;
    hub.repository("api").await;
    hub.connect().await;
    for _ in 0..3 {
        create(&hub, "It is slow").await;
    }
    let service = PlacementService { store: hub.inner.store.clone(), deciders: hub.deciders.clone() };
    let stop = CancellationToken::new();
    let running = tokio::spawn(Box::new(service).run(stop.clone()));
    settled(&hub).await;
    assert_eq!(hub.played.times(), 1);
    stop.cancel();
    running.await.unwrap().unwrap();
}

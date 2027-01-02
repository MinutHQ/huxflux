//! The service as it runs in the hub.

use std::{sync::Arc, time::Duration};

use crate::support::{User, World};
use huxflux_agents::answer_question;
use huxflux_attention::{AttentionService, CHANGED};
use huxflux_kernel::Supervisor;
use huxflux_protocol::Event;
use serde_json::{Value, json};
use tokio::{sync::broadcast::Receiver, time::timeout};

async fn next(events: &mut Receiver<Arc<Event>>) -> Value {
    let changed = async {
        loop {
            let event = events.recv().await.unwrap();
            if event.kind == CHANGED {
                return event.data.clone();
            }
        }
    };
    timeout(Duration::from_secs(20), changed).await.unwrap()
}

#[tokio::test]
async fn clients_hear_when_the_list_changes() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let turn = world.start(ann).await;
    let first = world.ask(turn, "one").await;
    let mut events = world.hub.store.subscribe();
    let service = AttentionService { store: world.hub.store.clone() };
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    let first_key = first.to_string();
    assert_eq!(next(&mut events).await, json!({ "added": [first_key], "removed": [], "count": 1 }));

    let second = world.ask(turn, "two").await.to_string();
    assert_eq!(next(&mut events).await, json!({ "added": [second], "removed": [], "count": 2 }));
    world.run(move |tx| answer_question(tx, User, first, json!({ "content": null }))).await;
    assert_eq!(next(&mut events).await, json!({ "added": [], "removed": [first_key], "count": 1 }));
}

#[tokio::test]
async fn whatever_happens_later_it_waits_since_it_began() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let turn = world.start(ann).await;
    let mut events = world.hub.store.subscribe();
    let service = AttentionService { store: world.hub.store.clone() };
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    let before = huxflux_store::Clock::default().now().as_millisecond();
    let question = world.ask(turn, "one").await;
    while next(&mut events).await["count"] != 1 {}
    let since = world.needs().await[0].since_ms;
    let now = huxflux_store::Clock::default().now().as_millisecond();
    assert!((before..=now).contains(&since), "{before} {since} {now}");

    tokio::time::sleep(Duration::from_millis(20)).await;
    let other = world.ask(turn, "two").await;
    while next(&mut events).await["count"] != 2 {}
    let needs = world.needs().await;
    assert_eq!(
        needs.iter().map(|need| &need.key).collect::<Vec<_>>(),
        [&question.to_string(), &other.to_string()]
    );
    assert_eq!(needs[0].since_ms, since);
    assert!(needs[1].since_ms > since);
}

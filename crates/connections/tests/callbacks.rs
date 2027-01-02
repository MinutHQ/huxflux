use std::{collections::BTreeSet, time::Duration};

use crate::support::{Receiver, World, form, rights};
use huxflux_access::Rights;
use reqwest::Method;
use serde_json::json;

#[tokio::test]
async fn it_tells_the_newest_state_and_the_result_and_then_forgets_the_address() {
    let mut world = World::new().await;
    let mut receiver = Receiver::new(&world).await;
    let (id, turn) = world.working("Go").await;
    receiver.add(&world, id, "a").await;
    world.call().await;
    assert!(receiver.calls().is_empty(), "nothing has changed yet");
    world.asks(turn, form("Which one?")).await;
    world.refresh().await;
    world.call().await;
    world.call().await;
    let calls = receiver.calls();
    assert_eq!(calls.len(), 1, "each change once");
    let headers = &calls[0].headers;
    assert_eq!(headers["authorization"], "Bearer secret");
    assert_eq!(headers["x-a2a-notification-token"], "token");
    assert_eq!(headers["content-type"], "application/a2a+json");
    assert_eq!(calls[0].body["task"]["status"]["state"], json!("TASK_STATE_INPUT_REQUIRED"));
    world.finish(turn, "Done.").await;
    world.refresh().await;
    world.call().await;
    let last = receiver.calls().remove(0).body;
    assert_eq!(last["task"]["artifacts"][0]["parts"][0]["text"], json!("Done."));
    assert_eq!(world.callbacks().await, 0, "with its secrets");
}

#[tokio::test]
async fn it_tries_again_later_and_gives_up_at_some_time() {
    let mut world = World::new().await;
    let mut receiver = Receiver::new(&world).await;
    let (id, turn) = world.working("Go").await;
    receiver.add(&world, id, "a").await;
    receiver.answer(503);
    world.finish(turn, "Done.").await;
    world.refresh().await;
    world.call().await;
    world.call().await;
    assert_eq!(receiver.calls().len(), 1, "not at once");
    for _ in 0..8 {
        world.hub.store.clock.advance(Duration::from_secs(7200));
        world.call().await;
    }
    assert_eq!(receiver.calls().len(), 5);
    assert_eq!(world.callbacks().await, 0);
}

#[tokio::test]
async fn it_follows_no_redirect() {
    let mut world = World::new().await;
    let mut receiver = Receiver::new(&world).await;
    let (id, turn) = world.working("Go").await;
    receiver.add(&world, id, "a").await;
    receiver.answer(307);
    world.finish(turn, "Done.").await;
    world.refresh().await;
    world.call().await;
    assert_eq!(receiver.paths(), ["/hooks/a"]);
}

#[tokio::test]
async fn an_address_is_called_only_as_long_as_the_user_allows_it() {
    let mut world = World::new().await;
    let mut receiver = Receiver::new(&world).await;
    let (id, turn) = world.working("Go").await;
    receiver.add(&world, id, "a").await;
    world.allow(Rights { callbacks: BTreeSet::new(), ..rights(world.machine) }).await;
    world.asks(turn, form("Which one?")).await;
    world.refresh().await;
    world.call().await;
    assert_eq!((receiver.calls().len(), world.callbacks().await), (0, 0));

    receiver.allow(&world).await;
    receiver.add(&world, id, "a").await;
    world.take_back().await;
    world.catch_up().await;
    assert_eq!(world.callbacks().await, 0, "even if the machine never says that it stopped");
    world.call().await;
    assert_eq!(receiver.calls().len(), 0);
}

#[tokio::test]
async fn a_message_can_be_repeated_with_its_address_after_the_end() {
    let mut world = World::new().await;
    let receiver = Receiver::new(&world).await;
    let client = world.serve().await;
    let message = json!({
        "message": { "messageId": "m", "role": "ROLE_USER", "parts": [{ "text": "Go" }] },
        "configuration": {
            "returnImmediately": true, "taskPushNotificationConfig": { "url": receiver.address("a") },
        },
    });
    let send = async || {
        let request = client.request(Method::POST, "/a2a/message:send").header("a2a-version", "1.0");
        request.json(&message).send().await.unwrap().status()
    };
    for _ in 0..2 {
        assert_eq!(send().await, 200);
        assert_eq!(world.callbacks().await, 1);
    }
    world.prepare().await;
    let turn = world.started().await.turn;
    world.finish(turn, "Done.").await;
    world.refresh().await;
    world.call().await;
    assert_eq!(send().await, 200);
    assert_eq!(world.callbacks().await, 0);
}

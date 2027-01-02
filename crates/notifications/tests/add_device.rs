use crate::support::{MOMENT, User, World, at};
use huxflux_kernel::AgentId;
use huxflux_notifications::{NewDevice, add_device};
use huxflux_policy::{Caller, Subject};
use serde_json::json;

#[tokio::test]
async fn a_new_device_hears_only_about_what_happens_from_now_on() {
    let mut world = World::new().await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    world.asks(ann, "Before?").await;
    world.phone("one").await;
    world.asks(bob, "After?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["bob: After?"]);
}

#[tokio::test]
async fn an_app_that_adds_itself_again_replaces_its_address() {
    let mut world = World::new().await;
    let client = world.client().await;
    let first = world.add(client, "old").await;
    assert_eq!(world.add(client, "new").await, first);
    assert_eq!(world.devices().await.len(), 1);
    let ann = world.worker("ann").await;
    world.asks(ann, "Which?").await;
    world.pass(MOMENT).await;
    assert_eq!((world.phones.heard("old").len(), world.phones.heard("new").len()), (0, 1));
}

#[tokio::test]
async fn a_device_needs_a_known_way_an_address_and_the_user() {
    let world = World::new().await;
    let client = world.client().await;
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    for (caller, new, expected) in [
        (agent, at("one"), "user_only"),
        (User, NewDevice { way: "pigeon".into(), ..at("one") }, "unknown_way"),
        (User, NewDevice { address: json!({}), ..at("one") }, "invalid_address"),
        (User, NewDevice { name: " ".into(), ..at("one") }, "invalid_name"),
    ] {
        let ways = world.ways.clone();
        let added = world.hub.write(move |tx| add_device(tx, caller, &ways, client, new)).await;
        assert_eq!(added.unwrap_err().code(), expected);
    }
}

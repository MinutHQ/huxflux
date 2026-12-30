use std::time::Duration;

use crate::support::{MOMENT, User, World};
use huxflux_access::remove_client;
use huxflux_notifications::{Failure, remove_device};

const HOUR: Duration = Duration::from_hours(1);

#[tokio::test]
async fn a_removed_device_gets_nothing_that_was_planned() {
    let mut world = World::new().await;
    let one = world.phone("one").await;
    world.phone("two").await;
    let ann = world.worker("ann").await;
    world.asks(ann, "Which?").await;
    world.settle().await;
    world.run(move |tx| remove_device(tx, User, one)).await;
    world.pass(MOMENT).await;
    assert_eq!((world.phones.heard("one").len(), world.phones.heard("two").len()), (0, 1));
    let again = world.hub.write(move |tx| remove_device(tx, User, one)).await;
    assert_eq!(again.unwrap_err().code(), "device_not_found");
}

#[tokio::test]
async fn an_app_whose_access_was_taken_back_gets_nothing_more() {
    let mut world = World::new().await;
    let client = world.client().await;
    world.add(client, "one").await;
    let ann = world.worker("ann").await;
    world.asks(ann, "Which?").await;
    world.settle().await;
    world.clock.advance(MOMENT);
    world.run(move |tx| remove_client(tx, User, client)).await;
    world.pass(HOUR).await;
    assert_eq!(world.phones.heard("one"), [""; 0]);
    assert_eq!(world.devices().await, []);
}

#[tokio::test]
async fn a_device_that_no_longer_exists_is_forgotten() {
    let mut world = World::new().await;
    world.phone("one").await;
    world.phones.fail([Failure::Gone]);
    let ann = world.worker("ann").await;
    let question = world.asks(ann, "Which?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.devices().await, []);
    world.answer(question).await;
    world.pass(HOUR).await;
    assert_eq!(world.phones.heard("one").len(), 1);
}

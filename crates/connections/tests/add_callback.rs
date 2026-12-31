use std::collections::BTreeSet;

use crate::support::{World, rights};
use huxflux_access::Rights;
use huxflux_connections::{NewCallback, Proof, add_callback};
use huxflux_kernel::OutsideRequestId;
use huxflux_protocol::Outcome;

async fn add(world: &World, request: OutsideRequestId, id: &str, url: &str) -> Result<String, &'static str> {
    let new = NewCallback { id: Some(id.into()), url: url.into(), proof: Proof::default() };
    let me = world.me;
    world.run(move |tx| Ok(add_callback(tx, me, request, &new)?.id)).await
}

#[tokio::test]
async fn only_approved_addresses_are_called() {
    let mut world = World::new().await;
    let (id, turn) = world.working("Go").await;
    assert_eq!(add(&world, id, "1", "https://a.dev/hooks/x").await, Err("address_not_allowed"));
    let callbacks = BTreeSet::from(["https://a.dev/hooks".parse().unwrap()]);
    world.allow(Rights { callbacks, ..rights(world.machine) }).await;
    for url in [
        "https://a.dev/hooks2",
        "https://a.dev/hooks/../admin",
        "https://a.dev:8443/hooks",
        "https://a.dev@b.dev/hooks",
        "http://a.dev/hooks",
        "http://169.254.169.254/hooks",
    ] {
        assert_eq!(add(&world, id, "1", url).await, Err("address_not_allowed"), "{url}");
    }
    for number in 0..5 {
        add(&world, id, &number.to_string(), "https://a.dev/hooks/x").await.unwrap();
    }
    assert_eq!(add(&world, id, "5", "https://a.dev/hooks/x").await, Err("too_many_callbacks"));
    add(&world, id, "4", "https://a.dev/hooks/y").await.unwrap();
    world.end(turn, Outcome::Finished).await;
    assert_eq!(add(&world, id, "4", "https://a.dev/hooks/x").await, Err("request_ended"));
}

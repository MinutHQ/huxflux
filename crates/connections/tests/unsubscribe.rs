use crate::support::{
    Receiver, World, connect,
    hooks::{FINISHED, subscribe, wanted},
    mcp,
    official::event_message,
};
use serde_json::{Value, json};

#[tokio::test]
async fn nothing_more_is_sent_and_only_the_owner_can_end_it() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let asked = wanted(FINISHED, &receiver.address("a"));
    subscribe(&client, asked.clone()).await;
    world.finished().await;
    assert_eq!(world.hooks().await, (1, 1));
    let end = async |client| {
        let target = json!({ "name": FINISHED, "delivery": { "url": asked["delivery"]["url"] } });
        mcp(client, "events/unsubscribe", target, false).await.1
    };
    let missing = |answer: Value| {
        event_message("NotFoundError", &answer);
        assert_eq!(answer["data"], json!({ "kind": "subscription" }));
    };
    let (_, theirs) = connect(&world.hub, crate::support::rights(world.machine)).await;
    let other = world.client(&theirs).await;
    missing(end(&other).await);
    assert_eq!(world.hooks().await, (1, 1));
    assert_eq!(end(&client).await["resultType"], json!("complete"));
    assert_eq!(world.hooks().await, (0, 0));
    world.call().await;
    assert!(receiver.calls().is_empty());
    missing(end(&client).await);
}

use crate::support::{World, connect, rights};
use huxflux_connections::{State, Voice, add_words};

#[tokio::test]
async fn a_request_ends_after_what_was_added() {
    let mut world = World::new().await;
    let (id, turn) = world.working("Go").await;
    let me = world.me;
    let add = async |world: &World, text: &'static str| {
        world.run(move |tx| add_words(tx, me, id, (text, &Voice::default()), Some("k"))).await
    };
    add(&world, "Use blue").await.unwrap();
    add(&world, "Use blue").await.unwrap();
    assert_eq!(add(&world, "Use red").await, Err("key_reused"));
    world.finish(turn, "Done").await;
    assert_eq!(world.state(id).await, State::Working, "the agent hasn't read all of it");
    let turn = world.started().await.turn;
    world.finish(turn, "Blue").await;
    let done = world.load(id).await;
    assert_eq!((done.state, done.result.as_deref()), (State::Completed, Some("Blue")));
    assert!(world.runner.pending().await.is_empty(), "it was sent once");

    let late = world.run(move |tx| add_words(tx, me, id, ("More", &Voice::default()), None)).await;
    assert_eq!(late, Err("request_ended"));
    let (other, _) = connect(&world.hub, rights(world.machine)).await;
    let theirs = world.run(move |tx| add_words(tx, other, id, ("More", &Voice::default()), None)).await;
    assert_eq!(theirs, Err("request_not_found"));
}

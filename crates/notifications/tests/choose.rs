use crate::support::{MOMENT, User, World};
use huxflux_attention::Kind;
use huxflux_notifications::{News, Topic, choose, overview};
use huxflux_policy::Scope;

#[tokio::test]
async fn an_agent_can_be_silenced_and_heard_again() {
    let mut world = World::new().await;
    world.phone("one").await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    world.run(move |tx| choose(tx, User, Scope::Agent(ann), None, Some(false))).await;
    let (first, turn) = (world.start(ann).await, world.start(bob).await);
    world.ask(first, "Which?").await;
    world.ask(turn, "Where?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["bob: Where?"]);

    world.run(move |tx| choose(tx, User, Scope::Agent(ann), None, None)).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one").len(), 0, "a choice is about what comes");
    world.ask(first, "Why?").await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one"), ["ann: Why?"]);
}

#[tokio::test]
async fn the_newest_choice_for_a_kind_is_the_only_one() {
    let world = World::new().await;
    let kinds = [Some(Topic::Need(Kind::Question)), Some(Topic::News(News::Finished)), None];
    for wanted in [Some(true), Some(false)] {
        for kind in kinds {
            world.run(move |tx| choose(tx, User, Scope::Default, kind, wanted)).await;
        }
    }
    let ways = world.ways.clone();
    let choices = world.hub.read(move |connection| overview(connection, &ways)).await.choices;
    assert_eq!((choices.len(), choices.iter().any(|choice| choice.wanted)), (3, false));
}

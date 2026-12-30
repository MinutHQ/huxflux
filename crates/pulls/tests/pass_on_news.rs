use crate::support::{MINUTE, Worker, World, comment, open};
use huxflux_agents::{Delivery, NewMessage, send_message};
use huxflux_kernel::Result;
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{Held, HeldReason, pass_on_news};

/// Comments by the user's account and by a stranger, a while after the last turn.
async fn commented() -> (World, Worker) {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(MINUTE).await;
    (world, worker)
}

fn say(world: &World, id: &str, by: &str) {
    let new = comment(id, by, &world.clock);
    world.host.update(1, |details| details.comments.push(new));
}

async fn held(world: &World) -> Vec<Held> {
    let id = world.id(1).await;
    world.hub.read(move |connection| huxflux_pulls::pull(connection, id)).await.held
}

async fn pass_on(world: &World, caller: Caller, worker: Worker, item: &'static str) -> Result<()> {
    let (hosts, id) = (world.hosts(), world.id(1).await);
    world.hub.write(move |tx| pass_on_news(tx, caller, &hosts, id, worker.agent, item)).await
}

#[tokio::test]
async fn the_users_own_words_are_told_when_no_agent_worked() {
    let (mut world, worker) = commented().await;
    say(&world, "mine", "me");
    world.pass(5 * MINUTE).await;
    assert!(world.told(worker).await.contains("me commented"));
    assert_eq!(held(&world).await, []);
    world.pass(30 * MINUTE).await;
    world.assert_not_told().await;
}

#[tokio::test]
async fn what_can_be_the_agents_own_is_held_until_the_user_passes_it_on() {
    let (mut world, worker) = commented().await;
    let new = NewMessage { text: "work".into(), files: Vec::new(), delivery: Delivery::NextTurn, key: None };
    world.hub.write(move |tx| send_message(tx, Caller::User, worker.agent, new)).await.unwrap();
    world.pass(MINUTE).await;
    say(&world, "during", "me");
    world.pass(5 * MINUTE).await;
    assert_eq!(world.told(worker).await, "work");
    say(&world, "just after", "me");
    world.pass(30 * MINUTE).await;
    world.assert_not_told().await;
    let item = |item: &str| Held { agent: worker.agent, item: item.into(), reason: HeldReason::MaybeOwn };
    assert_eq!(held(&world).await, [item("comment:during"), item("comment:just after")]);

    pass_on(&world, Caller::User, worker, "comment:during").await.unwrap();
    let text = world.told(worker).await;
    assert!(text.contains("about during") && !text.contains("just after"), "{text}");
    assert_eq!(held(&world).await, [item("comment:just after")]);
    pass_on(&world, Caller::User, worker, "comment:during").await.unwrap();
    world.pass(30 * MINUTE).await;
    world.assert_not_told().await;
}

#[tokio::test]
async fn strangers_are_held_and_only_the_user_passes_on() {
    let (mut world, worker) = commented().await;
    say(&world, "odd", "stranger");
    world.pass(5 * MINUTE).await;
    world.assert_not_told().await;
    assert_eq!(held(&world).await[0].reason, HeldReason::Stranger);
    let by_agent =
        pass_on(&world, Caller::Agent(Subject { agent: worker.agent, project: None }), worker, "comment:odd")
            .await;
    assert_eq!(by_agent.unwrap_err().code(), "user_only");
    let unknown = pass_on(&world, Caller::User, worker, "comment:other").await;
    assert_eq!(unknown.unwrap_err().code(), "news_not_found");
    pass_on(&world, Caller::User, worker, "comment:odd").await.unwrap();
    assert!(world.told(worker).await.contains("about odd"));
}

use crate::support::{MINUTE, Worker, World, comment, open};
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{CheckState, Held, HeldReason, PullNews, pass_on_news, pull_news, set_pull_news};

async fn published() -> (World, Worker) {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.publish(worker, "a", "1").await;
    world.host.put(open(1, "a", "1", &world.clock));
    world.pass(MINUTE).await;
    (world, worker)
}

async fn choose(world: &World, reviews: bool, checks: bool) {
    let new = PullNews { reviews, checks };
    world.hub.write(move |tx| set_pull_news(tx, Caller::User, new)).await.unwrap();
}

fn say(world: &World, id: &str) {
    let new = comment(id, "ann", &world.clock);
    world.host.update(1, |details| details.comments.push(new));
}

async fn held(world: &World) -> Vec<Held> {
    let id = world.id(1).await;
    world.hub.read(move |connection| huxflux_pulls::pull(connection, id)).await.held
}

#[tokio::test]
async fn each_kind_can_be_turned_off_alone() {
    let (mut world, worker) = published().await;
    choose(&world, false, true).await;
    say(&world, "while off");
    world.host.check(1, "test", CheckState::Failed);
    world.pass(6 * MINUTE).await;
    let text = world.told(worker).await;
    assert!(text.contains("\"test\" failed") && !text.contains("ann commented"), "{text}");
    let expected =
        Held { agent: worker.agent, item: "comment:while off".into(), reason: HeldReason::TurnedOff };
    assert_eq!(held(&world).await, [expected]);

    choose(&world, true, false).await;
    world.host.check(1, "lint", CheckState::Failed);
    say(&world, "while on");
    world.pass(6 * MINUTE).await;
    let text = world.told(worker).await;
    assert!(text.contains("about while on") && !text.contains("lint"), "{text}");
    assert_eq!(held(&world).await.len(), 2);
}

#[tokio::test]
async fn turning_it_on_again_sends_nothing_old_and_the_user_can_pass_it_on() {
    let (mut world, worker) = published().await;
    choose(&world, false, false).await;
    say(&world, "old");
    world.pass(5 * MINUTE).await;
    choose(&world, true, true).await;
    world.pass(30 * MINUTE).await;
    world.assert_not_told().await;
    assert_eq!(held(&world).await[0].reason, HeldReason::TurnedOff);

    let (hosts, id) = (world.hosts(), world.id(1).await);
    let pass_on =
        world.hub.write(move |tx| pass_on_news(tx, Caller::User, &hosts, id, worker.agent, "comment:old"));
    pass_on.await.unwrap();
    assert!(world.told(worker).await.contains("about old"));
    assert_eq!(held(&world).await, []);
}

#[tokio::test]
async fn only_the_user_changes_it_and_every_change_is_told_once() {
    let (world, worker) = published().await;
    assert_eq!(world.hub.read(pull_news).await, PullNews { reviews: true, checks: true });
    let agent = Caller::Agent(Subject { agent: worker.agent, project: None });
    let new = PullNews { reviews: false, checks: true };
    let refused = world.hub.write(move |tx| set_pull_news(tx, agent, new)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    choose(&world, false, true).await;
    choose(&world, false, true).await;
    assert_eq!(world.hub.events_about("pull-news").await, ["pull_news.changed"]);
}

use crate::support::{MINUTE, World, open};
use huxflux_kernel::{AgentId, PullId};
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{link_pull, unlink_pull};

async fn link(world: &World, caller: Caller, agent: AgentId, url: &str) -> Result<PullId, &'static str> {
    let address = world.hosts().find(url).map_err(|error| error.code())?;
    world.hub.write(move |tx| link_pull(tx, caller, agent, address)).await.map_err(|error| error.code())
}

#[tokio::test]
async fn the_user_can_link_one_that_cannot_be_found() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    let mut foreign = open(3, "x", "x", &world.clock);
    foreign.summary.from = None;
    world.host.put_in("them/lib", foreign);
    let url = "https://code.example/them/lib/-/3";
    let id = link(&world, Caller::User, worker.agent, url).await.unwrap();
    assert!(world.pull(3).await.summary.is_none(), "nobody asked the host yet");
    world.settle().await;
    let pull = world.pull(3).await;
    assert_eq!(pull.summary.unwrap().title, "Change 3");
    assert!(pull.links[0].is_by_user);
    assert_eq!(link(&world, Caller::User, worker.agent, url).await, Ok(id));
}

#[tokio::test]
async fn an_address_must_be_one_of_a_known_host_and_only_the_user_may_link() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    for url in ["https://elsewhere.example/a/b/-/1", "https://code.example/a/b", "", "7"] {
        assert_eq!(link(&world, Caller::User, worker.agent, url).await, Err("unknown_address"), "{url}");
    }
    let url = "https://code.example/me/app/-/1";
    let agent = Caller::Agent(Subject { agent: worker.agent, project: None });
    assert_eq!(link(&world, agent, worker.agent, url).await, Err("user_only"));
    assert_eq!(link(&world, Caller::User, AgentId::generate(), url).await, Err("agent_not_found"));
}

#[tokio::test]
async fn one_that_does_not_exist_says_so() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    link(&world, Caller::User, worker.agent, "https://code.example/me/app/-/9").await.unwrap();
    world.settle().await;
    assert_eq!(world.pull(9).await.problem.unwrap().code, "not_found");
}

#[tokio::test]
async fn a_link_stays_when_the_repository_gets_another_name() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.rename("me/before", "me/app");
    world.host.put(open(1, "x", "x", &world.clock));
    link(&world, Caller::User, worker.agent, "https://code.example/me/before/-/1").await.unwrap();
    world.pass(MINUTE).await;
    assert_eq!(world.found(worker).await, [("me/app".into(), 1)]);
    link(&world, Caller::User, worker.agent, "https://code.example/me/before/-/1").await.unwrap();
    world.pass(MINUTE).await;
    assert_eq!(world.found(worker).await, [("me/app".into(), 1)]);
}

#[tokio::test]
async fn a_removed_link_can_be_added_again() {
    let mut world = World::new().await;
    let worker = world.worker().await;
    let url = "https://code.example/me/app/-/1";
    let id = link(&world, Caller::User, worker.agent, url).await.unwrap();
    world.hub.write(move |tx| unlink_pull(tx, Caller::User, id, worker.agent)).await.unwrap();
    assert_eq!(world.numbers(worker).await, [0; 0]);
    link(&world, Caller::User, worker.agent, url).await.unwrap();
    assert_eq!(world.numbers(worker).await, [1]);
}

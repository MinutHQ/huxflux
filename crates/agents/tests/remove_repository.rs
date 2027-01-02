use crate::support::{as_agent, hub, load, new_agent, prepare, say, start};
use huxflux_agents::{create_agent, remove_repository};
use huxflux_kernel::{AgentId, MachineId, RepositoryId, Result};
use huxflux_policy::{Attempted, Caller::User};
use huxflux_testkit::Hub;
use huxflux_workspaces::{add_repository, repositories};

async fn repository(hub: &Hub, name: &'static str) -> RepositoryId {
    let url = format!("https://example.com/{name}.git");
    hub.write(move |tx| add_repository(tx, User, name, Some(&url))).await.unwrap()
}

async fn start_in(hub: &Hub, machine: MachineId, repository: RepositoryId) -> Result<AgentId> {
    let mut new = new_agent(machine, "worker");
    new.repository = Some(repository);
    match hub.write(move |tx| create_agent(tx, User, new)).await? {
        Attempted::Done(id) => Ok(id),
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

#[tokio::test]
async fn its_chats_are_archived_and_can_still_go_on() {
    let hub = hub();
    let machine = hub.pair().await;
    let (app, other) = (repository(&hub, "app").await, repository(&hub, "other").await);
    let one = start_in(&hub, machine, app).await.unwrap();
    let two = start_in(&hub, machine, other).await.unwrap();
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    prepare(&mut runner).await;

    hub.write(move |tx| remove_repository(tx, User, app)).await.unwrap();
    assert!(runner.pending().await.is_empty(), "nothing on the machine is touched");
    assert!(load(&hub, one).await.archived_at_ms.is_some());
    assert_eq!(load(&hub, two).await.archived_at_ms, None);
    let left: Vec<_> = hub.read(repositories).await.into_iter().map(|one| one.id).collect();
    assert_eq!(left, [other]);
    assert_eq!(start_in(&hub, machine, app).await.unwrap_err().code(), "repository_removed");

    say(&hub, one, "go on").await;
    start(&mut runner, "go on").await;
}

#[tokio::test]
async fn only_the_user_can_and_only_one_that_is_there() {
    let hub = hub();
    let app = repository(&hub, "app").await;
    let refused = hub.write(move |tx| remove_repository(tx, as_agent(AgentId::generate()), app)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let unknown = hub.write(|tx| remove_repository(tx, User, RepositoryId::generate())).await;
    assert_eq!(unknown.unwrap_err().code(), "repository_not_found");
}

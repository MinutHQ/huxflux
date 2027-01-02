use crate::support::{hub, load, new_agent, next_start, prepare, say};
use huxflux_agents::{add_repository, archive_agent, create_agent, delete_agent, remove_repository};
use huxflux_kernel::{AgentId, MachineId, RepositoryId};
use huxflux_policy::{Attempted, Caller::User};
use huxflux_testkit::Hub;
use huxflux_workspaces::NewRepository;

const FOLDER: &str = "/home/me/notes";

async fn add(hub: &Hub, machine: MachineId) -> RepositoryId {
    let new = NewRepository { name: "notes", folder: Some((machine, FOLDER)), ..NewRepository::default() };
    hub.write(move |tx| add_repository(tx, User, new)).await.unwrap().id
}

async fn start_in(hub: &Hub, machine: MachineId, repository: RepositoryId) -> AgentId {
    let mut new = new_agent(machine, "worker");
    new.repository = Some(repository);
    match hub.write(move |tx| create_agent(tx, User, new)).await.unwrap() {
        Attempted::Done(id) => id,
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

async fn is_archived(hub: &Hub, agent: AgentId) -> bool {
    load(hub, agent).await.archived_at_ms.is_some()
}

#[tokio::test]
async fn chats_that_were_archived_with_it_come_back() {
    let hub = hub();
    let machine = hub.pair().await;
    let id = add(&hub, machine).await;
    let (here, before, deleted) = (
        start_in(&hub, machine, id).await,
        start_in(&hub, machine, id).await,
        start_in(&hub, machine, id).await,
    );
    let mut runner = hub.connect(machine).await;
    for _ in 0..3 {
        prepare(&mut runner).await;
    }
    say(&hub, here, "first").await;
    next_start(&mut runner).await;
    say(&hub, here, "second").await;
    hub.write(move |tx| archive_agent(tx, User, before)).await.unwrap();
    hub.write(move |tx| remove_repository(tx, User, id)).await.unwrap();
    hub.write(move |tx| delete_agent(tx, User, deleted, true)).await.unwrap();
    assert!(is_archived(&hub, here).await);

    assert_eq!(add(&hub, machine).await, id);
    assert!(!is_archived(&hub, here).await);
    assert!(is_archived(&hub, before).await, "the user had put it away");
    assert!(is_archived(&hub, deleted).await);

    // What the user does with a chat later counts, not that it once went with the repository.
    hub.write(move |tx| archive_agent(tx, User, here)).await.unwrap();
    hub.write(move |tx| remove_repository(tx, User, id)).await.unwrap();
    add(&hub, machine).await;
    assert!(is_archived(&hub, here).await);
}

use crate::support::{Maker, User, hub, maker, package, push_next, pushed, run, titled};
use huxflux_artifacts::{
    Filter, Gift, GivenTo, NewVersion, Receiver, Visitor, allow_agents, artifact, artifacts, give_artifact,
    manifest_for, shared_artifact,
};
use huxflux_commonartifacts::{Right, Rights};
use huxflux_kernel::{ArtifactId, ProjectId};
use huxflux_testkit::Hub;
use serde_json::Value;

async fn give(hub: &Hub, id: ArtifactId, receiver: Receiver, gift: Gift) {
    run(hub, move |tx| give_artifact(tx, User, id, GivenTo { receiver, gift })).await.unwrap();
}

async fn allow(hub: &Hub, id: ArtifactId, rights: &[Right]) {
    let rights: Rights = rights.iter().copied().collect();
    run(hub, move |tx| allow_agents(tx, User, id, &rights)).await.unwrap();
}

/// Which version this agent sees, and whether the list says the same.
async fn sees(hub: &Hub, one: Maker, id: ArtifactId) -> Option<u32> {
    let caller = one.caller();
    let found = hub.store.read(move |connection| artifact(connection, caller, id)).await;
    let filter = Filter { limit: 50, ..Filter::default() };
    let listed = hub.read(move |connection| artifacts(connection, caller, filter)).await;
    let listed = listed.iter().find(|artifact| artifact.id == id).map(|artifact| artifact.version);
    let version = found.ok().map(|details| details.artifact.version);
    assert_eq!(listed, version);
    version
}

#[tokio::test]
async fn an_agent_gets_what_the_user_gave_it_and_the_home_allows() {
    let hub = hub();
    let id = pushed(&hub, "1", Value::Null).await;
    let project = ProjectId::generate();
    let (one, two) = (maker(&hub).await, maker(&hub).await.within(project));
    assert_eq!((sees(&hub, one, id).await, sees(&hub, two, id).await), (None, None));
    give(&hub, id, Receiver::Agent(one.agent), Gift::Read).await;
    assert_eq!((sees(&hub, one, id).await, sees(&hub, two, id).await), (Some(1), None));
    give(&hub, id, Receiver::Project(project), Gift::Write).await;
    assert_eq!(sees(&hub, two, id).await, Some(1));

    assert_eq!(one.next(&hub, id, 1, "2").await, Err("read_only"));
    assert_eq!(two.next(&hub, id, 1, "2").await.unwrap().version, 2);
    allow(&hub, id, &[Right::Read]).await;
    assert_eq!(two.next(&hub, id, 2, "3").await, Err("read_only"), "its home decides too");
    allow(&hub, id, &[]).await;
    // What an agent here made stays visible, but nothing that came from elsewhere.
    assert_eq!(sees(&hub, two, id).await, Some(2));
    let caller = two.caller();
    let old = hub.store.read(move |connection| manifest_for(connection, caller, id, 1)).await;
    assert_eq!(old.unwrap_err().code(), "version_not_found");

    allow(&hub, id, &[Right::Read]).await;
    give(&hub, id, Receiver::Agent(one.agent), Gift::Nothing).await;
    assert_eq!(sees(&hub, one, id).await, None);
    let caller = one.caller();
    let to = GivenTo { receiver: Receiver::Agent(one.agent), gift: Gift::Write };
    assert_eq!(run(&hub, move |tx| give_artifact(tx, caller, id, to)).await, Err("user_only"));
}

#[tokio::test]
async fn the_maker_does_not_see_what_came_later_from_elsewhere() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = maker.page(&hub, "1").await.id;
    let first = hub.read(move |connection| shared_artifact(connection, &Visitor::USER, id)).await.current;
    let next = package(&hub, "from elsewhere", Value::Null).await.replace("\"Page\"", "\"Secret plan\"");
    push_next(&hub, Visitor::USER, id, &first, next).await.unwrap();
    assert_eq!(sees(&hub, maker, id).await, Some(1));
    let caller = maker.caller();
    let seen = hub.read(move |connection| artifact(connection, caller, id)).await;
    assert_eq!((seen.artifact.title.as_str(), seen.versions.len()), ("Sales", 1), "not even its title");
    assert_eq!(maker.next(&hub, id, 1, "2").await, Err("newer_elsewhere"));
    let files = maker.send(&hub, &[("a.md", b"a")]).await;
    assert!(maker.publish(&hub, NewVersion { files, ..titled("Another") }).await.is_ok());
}

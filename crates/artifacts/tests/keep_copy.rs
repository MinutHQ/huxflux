use crate::support::{User, hub, load, maker, package, run};
use huxflux_artifacts::{
    Copied, Gift, GivenTo, NewComment, Origin, Published, Receiver, Visitor, artifact, comment_artifact,
    drop_copy, give_artifact, keep_copy, shared_artifact,
};
use huxflux_commonartifacts::{By, Person, Right, Rights};
use huxflux_kernel::ArtifactId;
use huxflux_testkit::Hub;
use serde_json::Value;

async fn copy(hub: &Hub, artifact: Option<ArtifactId>, html: &str, agents: &[Right]) -> Published {
    let ada = Person { id: "p1".into(), name: "Ada".into(), avatar: None };
    let copied = Copied {
        artifact,
        manifest: package(hub, html, Value::Null).await,
        by: By { person: Some(ada), agent: None },
        agents: agents.iter().copied().collect(),
    };
    run(hub, move |tx| keep_copy(tx, copied)).await.unwrap()
}

#[tokio::test]
async fn a_copy_belongs_to_its_home() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = copy(&hub, None, "1", &[Right::Read]).await.id;
    let to = GivenTo { receiver: Receiver::Agent(maker.agent), gift: Gift::Write };
    run(&hub, move |tx| give_artifact(tx, User, id, to)).await.unwrap();
    assert_eq!(load(&hub, id).await.artifact.origin, Origin::Elsewhere);
    let again = hub.store.read(move |connection| shared_artifact(connection, &Visitor::USER, id)).await;
    assert_eq!(again.unwrap_err().code(), "artifact_not_found", "this hub doesn't pass it on");
    let new = NewComment { version: 1, place: None, text: "a".into() };
    let refused = run(&hub, move |tx| comment_artifact(tx, User, id, new)).await;
    assert_eq!(refused, Err("not_the_home"));

    assert_eq!(copy(&hub, Some(id), "1", &[Right::Read]).await.version, 1);
    assert_eq!(copy(&hub, Some(id), "2", &[Right::Read]).await.version, 2);
    let caller = maker.caller();
    let seen = async || {
        let seen = hub.store.read(move |connection| artifact(connection, caller, id)).await;
        seen.map(|details| details.artifact.version).map_err(|error| error.code())
    };
    assert_eq!(seen().await, Ok(2));
    copy(&hub, Some(id), "2", &[]).await;
    assert_eq!(seen().await, Err("artifact_not_found"), "its home no longer allows agents");
    assert_eq!(maker.next(&hub, id, 2, "3").await, Err("artifact_not_found"));
}

#[tokio::test]
async fn losing_access_leaves_only_what_was_made_here() {
    let hub = hub();
    let maker = maker(&hub).await;
    let theirs = copy(&hub, None, "1", &[]).await.id;
    assert!(!run(&hub, move |tx| drop_copy(tx, theirs)).await.unwrap());
    let own = maker.page(&hub, "2").await.id;
    copy(&hub, Some(own), "3", &[]).await;
    let rights = load(&hub, own).await.artifact.home_agents;
    assert_eq!(rights, Some(Rights::default()));
    assert!(run(&hub, move |tx| drop_copy(tx, own)).await.unwrap());
    let left = load(&hub, own).await;
    assert_eq!((left.artifact.version, left.artifact.title.as_str()), (1, "Sales"));
    let gone: Vec<_> = left.versions.iter().map(|version| version.deleted).collect();
    assert_eq!(gone, [false, true]);
    assert_eq!(maker.next(&hub, own, 1, "4").await.unwrap().version, 3);
}

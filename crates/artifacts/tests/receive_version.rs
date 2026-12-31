use crate::support::{User, guest, hub, load, maker, package, push_next, pushed, run, uses};
use huxflux_artifacts::{
    Incoming, Target, Visitor, allow_agents, history, receive_version, remove_artifact, shared_artifact,
};
use huxflux_commonartifacts::{Obstacle, Right, sha256};
use huxflux_kernel::{ArtifactId, FileHash};
use huxflux_testkit::Hub;
use serde_json::Value;

async fn current(hub: &Hub, id: ArtifactId) -> String {
    hub.read(move |connection| shared_artifact(connection, &Visitor::User, id)).await.current
}

#[tokio::test]
async fn the_same_key_never_makes_two_artifacts() {
    let hub = hub();
    let id = pushed(&hub, "1", Value::Null).await;
    let other = package(&hub, "other", Value::Null).await;
    let wrong = Incoming { target: Target::New { project: None, key: "1".into() }, manifest: other };
    let refused = run(&hub, move |tx| receive_version(tx, &Visitor::User, &wrong)).await;
    assert_eq!(refused.map(drop), Err("key_reused"), "it was for something else");
    let manifest = package(&hub, "1", Value::Null).await;
    let again = Incoming { target: Target::New { project: None, key: "1".into() }, manifest };
    let same = again.clone();
    let known = run(&hub, move |tx| receive_version(tx, &Visitor::User, &same)).await.unwrap().unwrap();
    assert_eq!((known.id, known.version, known.is_new), (id, 1, false));
    run(&hub, move |tx| remove_artifact(tx, User, id)).await.unwrap();
    let late = run(&hub, move |tx| receive_version(tx, &Visitor::User, &again)).await;
    assert_eq!(late.map(drop), Err("artifact_deleted"), "a client that was away for a weekend");
}

#[tokio::test]
async fn a_version_needs_the_current_one_and_all_its_files() {
    let hub = hub();
    let id = pushed(&hub, "1", Value::Null).await;
    let first = current(&hub, id).await;
    let second = package(&hub, "2", Value::Null).await;
    let made = push_next(&hub, Visitor::User, id, &first, second.clone()).await.unwrap();
    assert_eq!((made.version, made.is_new), (2, true));
    let again = push_next(&hub, Visitor::User, id, &first, second.clone()).await.unwrap();
    assert_eq!((again.version, again.is_new), (2, false), "the answer was lost");
    let third = package(&hub, "3", Value::Null).await;
    assert_eq!(push_next(&hub, Visitor::User, id, &first, third.clone()).await, Err("artifact_changed"));
    assert_eq!(uses(&hub, FileHash::of(b"3")).await, 0);

    // A file that only an agent's machine has sent is missing for the user's other systems.
    let maker = maker(&hub).await;
    let theirs = maker.send(&hub, &[("a.txt", b"secret")]).await.remove(0).hash.to_string();
    let manifest = third.replace(&FileHash::of(b"3").to_string(), &theirs);
    let refused = push_next(&hub, Visitor::User, id, &first, manifest.clone()).await;
    assert_eq!(refused, Err("artifact_changed"), "this counts before missing files");
    let target = Target::Next { artifact: id, based_on: Some(sha256(second.as_bytes())) };
    let new = Incoming { target, manifest };
    let refused = run(&hub, move |tx| receive_version(tx, &Visitor::User, &new)).await.unwrap();
    assert_eq!(refused.unwrap_err(), Obstacle::Missing(vec![theirs]));
    assert_eq!(load(&hub, id).await.artifact.version, 2);

    // Going back to an earlier version is a new entry with the same ID.
    let back = package(&hub, "1", Value::Null).await;
    push_next(&hub, Visitor::User, id, &sha256(second.as_bytes()), back).await.unwrap();
    let entries = hub.read(move |connection| history(connection, &Visitor::User, id)).await;
    let ids: Vec<_> = entries.iter().map(|entry| entry.id.clone()).collect();
    assert_eq!(ids, [first.clone(), sha256(second.as_bytes()), first]);
}

#[tokio::test]
async fn an_agent_elsewhere_needs_to_be_allowed_and_is_shown() {
    let hub = hub();
    let own = maker(&hub).await.page(&hub, "0").await.id;
    let first = current(&hub, own).await;
    let next = package(&hub, "1", Value::Null).await;
    let push = || push_next(&hub, guest(), own, &first, next.clone());
    assert_eq!(push().await, Err("artifact_not_found"), "agents elsewhere start with nothing");
    let read = [Right::Read].into_iter().collect();
    run(&hub, move |tx| allow_agents(tx, User, own, &read)).await.unwrap();
    assert_eq!(push().await, Err("not_allowed"));
    let write = [Right::Read, Right::Write].into_iter().collect();
    run(&hub, move |tx| allow_agents(tx, User, own, &write)).await.unwrap();
    assert_eq!(push().await.unwrap().version, 2);
    let entries = hub.read(move |connection| history(connection, &Visitor::User, own)).await;
    let by = entries.into_iter().map(|entry| entry.by.unwrap());
    let (names, people): (Vec<_>, Vec<_>) =
        by.map(|by| (by.agent.unwrap().name, by.person.unwrap().id)).unzip();
    assert_eq!(names, ["Report", "worker"]);
    assert_eq!(people[0], people[1], "both for the same person");
}

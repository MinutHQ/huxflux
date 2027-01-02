use crate::support::{as_agent, hub, ready_agent, said, talk};
use huxflux_agents::{go_back, open_version, versions};
use huxflux_kernel::{AgentId, VersionId};
use huxflux_policy::Caller;
use huxflux_protocol::{RESTORE_FILES, RestoreFiles};
use huxflux_testkit::Hub;

async fn open(hub: &Hub, id: AgentId, version: VersionId, files: bool) -> Option<VersionId> {
    hub.write(move |tx| open_version(tx, Caller::User, id, version, files)).await.unwrap()
}

async fn listed(hub: &Hub, id: AgentId) -> Vec<VersionId> {
    let versions = hub.read(move |connection| versions(connection, id)).await;
    versions.iter().map(|version| version.id).collect()
}

#[tokio::test]
async fn both_versions_go_on_where_they_were() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let (second, _) = talk(&hub, &mut runner, agent, "two").await;
    let old = hub.write(move |tx| go_back(tx, Caller::User, agent, second, false)).await.unwrap().unwrap();
    talk(&hub, &mut runner, agent, "other").await;

    let new = open(&hub, agent, old, false).await.unwrap();
    assert_eq!(listed(&hub, agent).await, [new], "the old one is the present now");
    assert_eq!(said(&hub, agent).await, ["one", "reply to one", "two", "reply to two"]);
    let (_, start) = talk(&hub, &mut runner, agent, "three").await;
    assert_eq!((start.session.as_deref(), start.fork_at), (Some("session of one"), None));
    assert!(!start.handover);

    let old = open(&hub, agent, new, false).await.unwrap();
    assert_eq!(said(&hub, agent).await, ["one", "reply to one", "other", "reply to other"]);
    let (_, start) = talk(&hub, &mut runner, agent, "more").await;
    assert_eq!((start.session.as_deref(), start.fork_at), (Some("session of other"), None));
    open(&hub, agent, old, false).await.unwrap();
    assert_eq!(said(&hub, agent).await.last().unwrap(), "reply to three");
}

#[tokio::test]
async fn undoing_at_once_leaves_nothing_behind() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (first, _) = talk(&hub, &mut runner, agent, "one").await;
    let old = hub.write(move |tx| go_back(tx, Caller::User, agent, first, false)).await.unwrap().unwrap();
    assert_eq!(open(&hub, agent, old, false).await, None);
    assert_eq!(listed(&hub, agent).await, []);
    assert_eq!(said(&hub, agent).await, ["one", "reply to one"]);
}

#[tokio::test]
async fn the_files_of_a_version_come_back_with_it() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (first, _) = talk(&hub, &mut runner, agent, "one").await;
    let old = hub.write(move |tx| go_back(tx, Caller::User, agent, first, true)).await.unwrap().unwrap();
    let (command, _) = runner.expect::<RestoreFiles>(RESTORE_FILES).await;
    runner.done(command, &()).await;
    let new = open(&hub, agent, old, true).await.unwrap();
    let (command, restore) = runner.expect::<RestoreFiles>(RESTORE_FILES).await;
    assert_eq!((restore.saved, restore.keep_as), (old.to_string(), new.to_string()));
    runner.done(command, &()).await;
    assert_eq!(listed(&hub, agent).await, [new], "its files may differ, although nothing was said");
}

#[tokio::test]
async fn what_cannot_be_opened() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (first, _) = talk(&hub, &mut runner, agent, "one").await;
    let old = hub.write(move |tx| go_back(tx, Caller::User, agent, first, false)).await.unwrap().unwrap();
    let try_open = async |caller, version, files| {
        let opened = hub.write(move |tx| open_version(tx, caller, agent, version, files)).await;
        opened.unwrap_err().code()
    };
    assert_eq!(try_open(as_agent(agent), old, false).await, "user_only");
    assert_eq!(try_open(Caller::User, VersionId::generate(), false).await, "version_not_found");
    assert_eq!(try_open(Caller::User, old, true).await, "no_saved_files");
}

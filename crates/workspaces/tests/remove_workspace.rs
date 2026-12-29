#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::WorkspaceId;
use huxflux_policy::Caller;
use huxflux_protocol::{
    PREPARE_WORKSPACE, PrepareWorkspace, REMOVE_WORKSPACE, RemoveWorkspace, WorkspacePrepared,
};
use huxflux_testkit::Hub;
use huxflux_workspaces::{WorkspaceState, remove_workspace};
use support::{an_agent, create, hub, load, on_line, repository};

async fn remove(hub: &Hub, id: WorkspaceId, discard: bool) {
    hub.write(move |tx| remove_workspace(tx, Caller::User, id, discard)).await.unwrap();
}

#[tokio::test]
async fn unsaved_work_is_kept_until_the_user_discards_it() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let id = create(&hub, machine, on_line(repository, "a")).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (prepare, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(prepare, &WorkspacePrepared { folder: "/w/1".into(), line: None }).await;
    let refused = hub.write(move |tx| remove_workspace(tx, an_agent(), id, true)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    remove(&hub, id, false).await;
    remove(&hub, id, false).await;
    let (command, sent) = runner.expect::<RemoveWorkspace>(REMOVE_WORKSPACE).await;
    assert!(!sent.discard_changes);
    runner.fail(command, "unsaved_changes").await;
    let kept = load(&hub, id).await;
    assert_eq!((kept.state, kept.folder.as_deref()), (WorkspaceState::Ready, Some("/w/1")));
    assert_eq!(kept.failure.unwrap().code, "unsaved_changes");

    remove(&hub, id, true).await;
    let (command, sent) = runner.expect::<RemoveWorkspace>(REMOVE_WORKSPACE).await;
    assert!(sent.discard_changes);
    runner.done(command, &()).await;
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Removed);
    create(&hub, machine, on_line(repository, "a")).await.expect("the line is free again");
}

#[tokio::test]
async fn it_can_be_removed_while_it_is_being_prepared() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let id = create(&hub, machine, on_line(repository, "a")).await.unwrap();
    remove(&hub, id, false).await;
    let mut runner = hub.connect(machine).await;
    let (prepare, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(prepare, &WorkspacePrepared { folder: "/w/1".into(), line: None }).await;
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Removing);
    let (command, _) = runner.expect::<RemoveWorkspace>(REMOVE_WORKSPACE).await;
    runner.done(command, &()).await;
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Removed);
}

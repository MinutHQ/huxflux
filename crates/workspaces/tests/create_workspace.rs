#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, WorkspacePrepared};
use huxflux_workspaces::{NewWorkspace, WorkspaceState};
use support::{create, hub, load, on_line, repository};

#[tokio::test]
async fn it_is_ready_once_the_machine_says_so() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let id = create(&hub, machine, on_line(repository, "fix-login")).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!((prepare.workspace, prepare.line.as_deref()), (id, Some("fix-login")));
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Preparing);

    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    let ready = load(&hub, id).await;
    assert_eq!((ready.state, ready.folder.as_deref()), (WorkspaceState::Ready, Some("/w/1")));
    let topic = format!("workspace:{id}");
    assert_eq!(hub.events_about(&topic).await, ["workspace.created", "workspace.ready"]);
}

#[tokio::test]
async fn a_failure_is_shown_with_its_reason() {
    let hub = hub();
    let machine = hub.pair().await;
    let id = create(&hub, machine, NewWorkspace::default()).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(prepare.repository, None);
    runner.fail(command, "disk_full").await;
    let failed = load(&hub, id).await;
    assert_eq!(failed.state, WorkspaceState::Failed);
    assert_eq!(failed.failure.unwrap().code, "disk_full");
}

#[tokio::test]
async fn another_machine_cannot_answer_for_it() {
    let hub = hub();
    let (machine, other) = (hub.pair().await, hub.pair().await);
    let id = create(&hub, machine, NewWorkspace::default()).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    hub.connect(other).await.done(command, &WorkspacePrepared { folder: "/evil".into() }).await;
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Preparing);
}

#[tokio::test]
async fn two_agents_never_share_a_line() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    create(&hub, machine, on_line(repository, "a")).await.unwrap();
    let taken = create(&hub, machine, on_line(repository, "a")).await;
    assert_eq!(taken.unwrap_err().code(), "line_in_use");
    create(&hub, machine, on_line(repository, "b")).await.unwrap();
}

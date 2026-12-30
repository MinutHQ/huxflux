use std::time::Duration;

use crate::support::{an_agent, create, hub, load, on_line, repository};
use huxflux_kernel::{MachineId, WorkspaceId};
use huxflux_policy::Caller;
use huxflux_protocol::{
    Change, ChangeKind, FOLLOW_CHANGES, Failure, FollowChanges, PREPARE_WORKSPACE, PrepareWorkspace,
    READ_CHANGES, REMOVE_WORKSPACE, ReadChanges, RemoveWorkspace, WORKSPACE_CHANGES, WorkspaceChanges,
    WorkspacePrepared,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_web::Web;
use huxflux_workspaces::{
    ChangedFiles, Viewers, WorkspaceState, changed_files, read_changes, remove_workspace,
};

async fn preparing(hub: &Hub) -> (MachineId, WorkspaceId) {
    let (machine, repository) = (hub.pair().await, repository(hub).await);
    (machine, create(hub, machine, on_line(repository, "a")).await.unwrap())
}

async fn finish(runner: &mut Runner) {
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
}

async fn list(hub: &Hub, id: WorkspaceId) -> ChangedFiles {
    hub.read(move |connection| changed_files(connection, id)).await
}

fn report(workspace: WorkspaceId, all: bool, files: &[&str], gone: &[&str]) -> WorkspaceChanges {
    let added = |path: &&str| Change { path: (*path).into(), kind: ChangeKind::Added, lines: None };
    WorkspaceChanges {
        workspace,
        all,
        files: files.iter().map(added).collect(),
        gone: gone.iter().map(ToString::to_string).collect(),
        left_out: 0,
        failure: None,
        delayed: None,
    }
}

fn paths(list: &ChangedFiles) -> Vec<&str> {
    list.files.iter().map(|change| change.path.as_str()).collect()
}

#[tokio::test]
async fn the_machine_is_asked_once_the_workspace_is_ready() {
    let hub = hub();
    let (machine, id) = preparing(&hub).await;
    let early = hub.write(move |tx| read_changes(tx, Caller::User, id)).await;
    assert_eq!(early.unwrap_err().code(), "workspace_not_ready");
    let mut runner = hub.connect(machine).await;
    finish(&mut runner).await;
    let refused = hub.write(move |tx| read_changes(tx, an_agent(), id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    hub.write(move |tx| read_changes(tx, Caller::User, id)).await.unwrap();
    assert_eq!(runner.expect::<ReadChanges>(READ_CHANGES).await.1.workspace, id);
}

#[tokio::test]
async fn reports_are_added_to_the_list_and_only_differences_are_published() {
    let hub = hub();
    let (machine, id) = preparing(&hub).await;
    let mut runner = hub.connect(machine).await;
    finish(&mut runner).await;
    assert_eq!(list(&hub, id).await, ChangedFiles::default());
    let start = hub.store.read(huxflux_store::current_seq).await.unwrap();
    runner.say(WORKSPACE_CHANGES, &report(id, true, &["a/b", "a-b"], &[])).await;
    assert_eq!(paths(&list(&hub, id).await), ["a-b", "a/b"]);
    runner.say(WORKSPACE_CHANGES, &report(id, false, &["c"], &["a/b"])).await;
    runner.say(WORKSPACE_CHANGES, &report(id, true, &["c", "d"], &[])).await;
    let known = list(&hub, id).await;
    assert_eq!(paths(&known), ["c", "d"]);
    assert!(known.reading.read_at_ms.is_some());
    let huxflux_store::Replay::Events(events) = hub.store.events_after(start, 100).await.unwrap() else {
        panic!("nothing was removed")
    };
    let last = &events.last().unwrap().data;
    assert_eq!(
        (&last["files"][0]["path"], &last["files"][1], &last["gone"]),
        (&"d".into(), &().into(), &["a-b"].as_slice().into())
    );

    let failure = Failure { code: "gone".into(), message: "Gone.".into() };
    let failed = WorkspaceChanges { failure: Some(failure.clone()), ..report(id, false, &[], &[]) };
    runner.say(WORKSPACE_CHANGES, &failed).await;
    let after = list(&hub, id).await;
    assert_eq!((&after.files, after.reading.read_at_ms), (&known.files, known.reading.read_at_ms));
    assert_eq!(after.reading.failure, Some(failure));

    let other = hub.pair().await;
    hub.connect(other).await.say(WORKSPACE_CHANGES, &report(id, true, &["x"], &[])).await;
    assert_eq!(list(&hub, id).await, after, "another machine can't change it");

    hub.write(move |tx| remove_workspace(tx, Caller::User, id, true)).await.unwrap();
    let (command, _) = runner.expect::<RemoveWorkspace>(REMOVE_WORKSPACE).await;
    runner.done(command, &()).await;
    runner.say(WORKSPACE_CHANGES, &report(id, true, &["x"], &[])).await;
    assert_eq!(list(&hub, id).await, ChangedFiles::default());
}

#[tokio::test]
async fn a_machine_follows_as_long_as_someone_looks() {
    let hub = hub();
    let (machine, id) = preparing(&hub).await;
    let mut runner = hub.connect(machine).await;
    let (viewers, web) = (Viewers::new(Duration::ZERO), Web::new(hub.store.clone()));
    let first = viewers.show(&web, vec![id]).await.unwrap();
    let second = viewers.show(&web, vec![id, id]).await.unwrap();
    finish(&mut runner).await;
    let follow = |follow| FollowChanges { workspace: id, follow };
    let (command, content) = runner.expect::<FollowChanges>(FOLLOW_CHANGES).await;
    assert_eq!(content, follow(true));
    runner.done(command, &()).await;
    drop(second);
    drop(first);
    assert_eq!(runner.expect::<FollowChanges>(FOLLOW_CHANGES).await.1, follow(false));
    let missing = viewers.show(&web, vec![WorkspaceId::generate()]).await;
    assert_eq!(missing.err().unwrap().code(), "workspace_not_found");
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Ready);
}

#[tokio::test]
async fn a_quick_return_keeps_the_machine_following_and_a_restart_does_not() {
    let hub = hub();
    let (machine, id) = preparing(&hub).await;
    let mut runner = hub.connect(machine).await;
    finish(&mut runner).await;
    let (viewers, web) = (Viewers::new(Duration::from_hours(1)), Web::new(hub.store.clone()));
    for _ in 0..3 {
        drop(viewers.show(&web, vec![id]).await.unwrap());
    }
    let (_, content) = runner.expect::<FollowChanges>(FOLLOW_CHANGES).await;
    assert!(content.follow);
    assert_eq!(runner.pending().await.len(), 0);
    hub.write(Viewers::start).await.unwrap();
    assert!(!runner.expect::<FollowChanges>(FOLLOW_CHANGES).await.1.follow);
}

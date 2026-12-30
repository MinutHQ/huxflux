use crate::support::{create, hub, load, on_line, repository};
use huxflux_kernel::WorkspaceId;
use huxflux_policy::Caller;
use huxflux_protocol::{
    PREPARE_WORKSPACE, PrepareWorkspace, Published, RENAME_LINE, RenameLine, WORKSPACE_PUBLISHED,
    WorkspacePrepared, WorkspacePublished,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{NewWorkspace, rename_line, set_repository_folder};

async fn ready(hub: &Hub, line: &str) -> (WorkspaceId, Runner) {
    let (machine, repository) = (hub.pair().await, repository(hub).await);
    let id = create(hub, machine, on_line(repository, line)).await.unwrap();
    rename(hub, id, "too-early").await;
    let mut runner = hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    (id, runner)
}

async fn rename(hub: &Hub, id: WorkspaceId, wanted: &'static str) {
    hub.write(move |tx| rename_line(tx, id, wanted)).await.unwrap();
}

#[tokio::test]
async fn a_line_is_named_after_the_work_once() {
    let hub = hub();
    let (id, mut runner) = ready(&hub, "x/start").await;
    let other = on_line(load(&hub, id).await.repository.unwrap(), "x/fix-login");
    create(&hub, load(&hub, id).await.machine, other).await.unwrap();
    runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    rename(&hub, id, "x/fix-login").await;
    let (_, sent) = runner.expect::<RenameLine>(RENAME_LINE).await;
    assert_eq!((sent.workspace, sent.line.as_str()), (id, "x/fix-login-2"));
    rename(&hub, id, "x/other").await;
    assert_eq!(runner.pending().await, []);
}

#[tokio::test]
async fn a_line_with_a_good_name_keeps_it() {
    let hub = hub();
    let (id, mut runner) = ready(&hub, "x/fix-login-2").await;
    for name in ["x/fix-login", "x/other"] {
        rename(&hub, id, name).await;
    }
    assert_eq!(runner.pending().await, []);
}

#[tokio::test]
async fn published_work_keeps_its_name() {
    let hub = hub();
    let (id, mut runner) = ready(&hub, "x/start").await;
    let published = Published {
        address: "https://example.com/app".into(),
        line: Some("x/start".into()),
        commits: vec!["1".into()],
    };
    let report = WorkspacePublished { workspace: id, other_lines: Vec::new(), published: vec![published] };
    runner.say(WORKSPACE_PUBLISHED, &report).await;
    rename(&hub, id, "x/fix-login").await;
    assert_eq!(runner.pending().await, []);
}

#[tokio::test]
async fn the_line_in_the_users_own_folder_is_theirs() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    hub.write(move |tx| set_repository_folder(tx, Caller::User, repository, machine, "/app")).await.unwrap();
    let direct = NewWorkspace { repository: Some(repository), direct: true, ..NewWorkspace::default() };
    let id = create(&hub, machine, direct).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    let line = huxflux_protocol::WorkspaceLine { workspace: id, line: Some("main".into()), operation: None };
    runner.say(huxflux_protocol::WORKSPACE_LINE, &line).await;
    runner.done(command, &WorkspacePrepared { folder: "/app".into() }).await;
    rename(&hub, id, "x/fix-login").await;
    assert_eq!(runner.pending().await, []);
}

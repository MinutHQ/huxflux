use crate::support::{create, hub, load, on_line, repository};
use huxflux_policy::Caller;
use huxflux_protocol::{
    PREPARE_WORKSPACE, PrepareWorkspace, WORKSPACE_LINE, WorkspaceLine, WorkspacePrepared,
};
use huxflux_workspaces::{NewWorkspace, WorkspaceState, remove_workspace, set_repository_folder};

#[tokio::test]
async fn it_is_ready_once_the_machine_says_so() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let id = create(&hub, machine, on_line(repository, "fix-login")).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!((prepare.workspace, prepare.line.as_deref()), (id, Some("fix-login")));
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Preparing);

    let line = WorkspaceLine { workspace: id, line: Some("me/fix-login".into()), operation: None };
    runner.say(WORKSPACE_LINE, &line).await;
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    let ready = load(&hub, id).await;
    assert_eq!(ready.line.as_deref(), Some("me/fix-login"), "the machine knows best");
    assert_eq!((ready.state, ready.folder.as_deref()), (WorkspaceState::Ready, Some("/w/1")));
    let topic = format!("workspace:{id}");
    assert_eq!(
        hub.events_about(&topic).await,
        ["workspace.created", "workspace.line_changed", "workspace.ready"]
    );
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
    let second = create(&hub, machine, on_line(repository, "a")).await.unwrap();
    assert_eq!(load(&hub, second).await.line.as_deref(), Some("a-2"));
    create(&hub, machine, on_line(repository, "b")).await.unwrap();
}

#[tokio::test]
async fn one_worker_at_a_time_works_directly_in_the_users_folder() {
    let hub = hub();
    let (machine, sandbox, repository) = (hub.pair().await, hub.pair().await, repository(&hub).await);
    let folder = "/home/me/app/";
    hub.write(move |tx| set_repository_folder(tx, Caller::User, repository, machine, folder)).await.unwrap();
    let direct = || NewWorkspace { repository: Some(repository), direct: true, ..NewWorkspace::default() };
    let nowhere = create(&hub, sandbox, direct()).await;
    assert_eq!(nowhere.unwrap_err().code(), "no_folder_on_machine");

    let id = create(&hub, machine, direct()).await.unwrap();
    assert_eq!(load(&hub, id).await.used_folder.as_deref(), Some("/home/me/app"));
    assert_eq!(create(&hub, machine, direct()).await.unwrap_err().code(), "folder_in_use");
    create(&hub, machine, on_line(repository, "a")).await.unwrap();

    let mut runner = hub.connect(machine).await;
    let (_, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert!(prepare.direct);
    runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    hub.write(move |tx| remove_workspace(tx, Caller::User, id, false)).await.unwrap();
    let (remove, _) = runner.expect::<serde_json::Value>(huxflux_protocol::REMOVE_WORKSPACE).await;
    runner.done(remove, &()).await;
    create(&hub, machine, direct()).await.unwrap();
}

#[tokio::test]
async fn working_directly_uses_what_is_open_in_the_folder() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let with_line = NewWorkspace { direct: true, ..on_line(repository, "a") };
    let without_repository = NewWorkspace { direct: true, ..NewWorkspace::default() };
    for new in [with_line, without_repository] {
        assert_eq!(create(&hub, machine, new).await.unwrap_err().code(), "invalid_direct");
    }
}

#[tokio::test]
async fn the_line_is_what_the_machine_last_said() {
    let hub = hub();
    let (machine, other, repository) = (hub.pair().await, hub.pair().await, repository(&hub).await);
    let id = create(&hub, machine, on_line(repository, "a")).await.unwrap();
    let second = create(&hub, machine, on_line(repository, "b")).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    let on = |workspace, line: Option<&str>, operation: Option<&str>| WorkspaceLine {
        workspace,
        line: line.map(Into::into),
        operation: operation.map(Into::into),
    };
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    // The same twice, and one that another workspace is on, which the machine knows better than we do.
    for (line, operation) in [
        (Some("new"), None),
        (Some("new"), None),
        (Some("new"), Some("rebase")),
        (Some("new"), None),
        (Some("b"), None),
        (None, None),
    ] {
        runner.say(WORKSPACE_LINE, &on(id, line, operation)).await;
        let now = load(&hub, id).await;
        assert_eq!((now.line.as_deref(), now.operation.as_deref()), (line, operation));
        assert_eq!(now.state, WorkspaceState::Ready);
    }
    let changes = hub.events_about(&format!("workspace:{id}")).await;
    assert_eq!(changes.iter().filter(|kind| *kind == "workspace.line_changed").count(), 5);

    let mut stranger = hub.connect(other).await;
    stranger.say(WORKSPACE_LINE, &on(second, Some("evil"), None)).await;
    assert_eq!(load(&hub, second).await.line.as_deref(), Some("b"));
}

#[tokio::test]
async fn a_new_line_does_not_disturb_a_command() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let id = create(&hub, machine, on_line(repository, "a")).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (prepare, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    let on = |line: &str| WorkspaceLine { workspace: id, line: Some(line.into()), operation: None };
    runner.say(WORKSPACE_LINE, &on("b")).await;
    runner.done(prepare, &WorkspacePrepared { folder: "/w/1".into() }).await;
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Ready);
    // The old name is free again, and the new one is not.
    create(&hub, machine, on_line(repository, "a")).await.unwrap();
    let taken = create(&hub, machine, on_line(repository, "b")).await.unwrap();
    assert_eq!(load(&hub, taken).await.line.as_deref(), Some("b-2"));
    runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;

    hub.write(move |tx| remove_workspace(tx, Caller::User, id, false)).await.unwrap();
    let (remove, _) = runner.expect::<serde_json::Value>(huxflux_protocol::REMOVE_WORKSPACE).await;
    runner.say(WORKSPACE_LINE, &on("c")).await;
    runner.done(remove, &()).await;
    let removed = load(&hub, id).await;
    assert_eq!((removed.state, removed.line.as_deref()), (WorkspaceState::Removed, Some("c")));
}

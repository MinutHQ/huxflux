use crate::support::{create, hub, load, on_line, repository};
use huxflux_kernel::{CommandId, RepositoryId, WorkspaceId};
use huxflux_policy::Caller::User;
use huxflux_protocol::{
    Limits, PREPARE_WORKSPACE, PrepareWorkspace, RUN_SETUP, RunSetup, RunsIn, SetupDone, WorkspacePrepared,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{
    NewWorkspace, Setup, SetupScript, SetupState, begin_setup, run_setup, set_repository_folder,
    set_setup_script, setup, waits_for_setup,
};

async fn write_script(hub: &Hub, id: RepositoryId, script: &'static str, wait: bool) {
    let script = SetupScript { script: script.into(), wait };
    hub.write(move |tx| set_setup_script(tx, User, id, script)).await.unwrap();
}

/// A workspace that has just become ready.
async fn ready(hub: &Hub, change: impl FnOnce(&mut NewWorkspace)) -> (WorkspaceId, Runner, RepositoryId) {
    let (machine, repository) = (hub.pair().await, repository(hub).await);
    let folder =
        move |tx: &mut huxflux_store::Tx<'_>| set_repository_folder(tx, User, repository, machine, "/a");
    hub.write(folder).await.unwrap();
    let mut new = on_line(repository, "a");
    change(&mut new);
    let id = create(hub, machine, new).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    (id, runner, repository)
}

async fn begin(hub: &Hub, id: WorkspaceId) {
    let workspace = load(hub, id).await;
    hub.write(move |tx| begin_setup(tx, &workspace, Limits::full(RunsIn::Machine))).await.unwrap();
}

async fn again(hub: &Hub, id: WorkspaceId) -> &'static str {
    let result = hub.write(move |tx| run_setup(tx, id, Limits::default())).await;
    result.err().map_or("worked", |error| error.code())
}

async fn last(hub: &Hub, id: WorkspaceId) -> Option<Setup> {
    hub.read(move |connection| setup(connection, id)).await
}

async fn waits(hub: &Hub, id: WorkspaceId) -> bool {
    hub.read(move |connection| waits_for_setup(connection, id)).await
}

async fn done(runner: &mut Runner, command: CommandId, exit: Option<i32>) {
    runner.done(command, &SetupDone { exit, output: "said".into() }).await;
}

#[tokio::test]
async fn it_runs_once_by_itself_and_again_when_asked() {
    let hub = hub();
    let (id, mut runner, repository) = ready(&hub, |_| {}).await;
    begin(&hub, id).await;
    assert_eq!((last(&hub, id).await, again(&hub, id).await), (None, "no_setup_script"));

    write_script(&hub, repository, "install", true).await;
    begin(&hub, id).await;
    let (command, run) = runner.expect::<RunSetup>(RUN_SETUP).await;
    assert_eq!(
        (run.workspace, run.script.as_str(), run.limits),
        (id, "install", Limits::full(RunsIn::Machine))
    );
    assert!(waits(&hub, id).await);
    assert_eq!(again(&hub, id).await, "setup_running");
    done(&mut runner, command, Some(0)).await;
    let ended = last(&hub, id).await.unwrap();
    assert_eq!((ended.state, ended.exit, ended.output.as_str()), (SetupState::Done, Some(0), "said"));
    assert_eq!((ended.terminal, waits(&hub, id).await), (run.terminal, false));

    begin(&hub, id).await;
    write_script(&hub, repository, "better", false).await;
    assert_eq!(again(&hub, id).await, "worked");
    let (command, run) = runner.expect::<RunSetup>(RUN_SETUP).await;
    assert_eq!((run.script.as_str(), run.limits), ("better", Limits::default()), "only that one");
    assert!(!waits(&hub, id).await, "the user chose not to wait");
    // An answer to the first one, which arrives late.
    done(&mut runner, CommandId::generate(), Some(0)).await;
    assert_eq!(last(&hub, id).await.unwrap().state, SetupState::Running);
    done(&mut runner, command, None).await;
    assert_eq!(last(&hub, id).await.unwrap().state, SetupState::Failed);
}

#[tokio::test]
async fn a_script_that_fails_or_can_not_run_keeps_nobody_waiting() {
    let hub = hub();
    let (id, mut runner, repository) = ready(&hub, |_| {}).await;
    write_script(&hub, repository, "install", true).await;
    begin(&hub, id).await;
    let (command, _) = runner.expect::<RunSetup>(RUN_SETUP).await;
    done(&mut runner, command, Some(2)).await;
    assert_eq!((last(&hub, id).await.unwrap().state, waits(&hub, id).await), (SetupState::Failed, false));

    again(&hub, id).await;
    let (command, _) = runner.expect::<RunSetup>(RUN_SETUP).await;
    runner.fail(command, "limits_unavailable").await;
    let failed = last(&hub, id).await.unwrap();
    assert_eq!((failed.state, waits(&hub, id).await), (SetupState::Failed, false));
    assert_eq!(failed.failure.unwrap().code, "limits_unavailable");
}

#[tokio::test]
async fn the_users_own_folder_is_left_as_it_is() {
    let hub = hub();
    let direct = |new: &mut NewWorkspace| (new.direct, new.line, new.base) = (true, None, None);
    let (id, _, repository) = ready(&hub, direct).await;
    write_script(&hub, repository, "install", true).await;
    begin(&hub, id).await;
    assert_eq!(last(&hub, id).await, None);
}

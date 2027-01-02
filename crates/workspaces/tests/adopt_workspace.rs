use crate::support::{an_agent, create, hub, load, on_line, repository};
use huxflux_kernel::{MachineId, RepositoryId, Result, WorkspaceId};
use huxflux_policy::Caller;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, WorkspacePrepared};
use huxflux_testkit::Hub;
use huxflux_workspaces::{NewWorkspace, WorkspaceState, adopt_workspace, set_repository_folder};

async fn adopt(
    hub: &Hub,
    caller: Caller,
    (machine, repository): (MachineId, RepositoryId),
    folder: &'static str,
) -> Result<WorkspaceId, &'static str> {
    let base = Some("main".to_owned());
    let adopted = hub.write(move |tx| adopt_workspace(tx, caller, machine, repository, folder, base)).await;
    adopted.map_err(|error| error.code())
}

#[tokio::test]
async fn work_goes_on_in_the_folder_that_has_it() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let id = adopt(&hub, Caller::User, (machine, repository), "/trees/fix/").await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!((prepare.direct, prepare.base.as_deref()), (true, Some("main")));
    assert_eq!(prepare.repository.unwrap().folder.as_deref(), Some("/trees/fix"));
    runner.done(command, &WorkspacePrepared { folder: "/trees/fix".into() }).await;
    let known = load(&hub, id).await;
    assert_eq!((known.state, known.used_folder.as_deref()), (WorkspaceState::Ready, Some("/trees/fix")));
    create(&hub, machine, on_line(repository, "a")).await.unwrap();
}

#[tokio::test]
async fn a_folder_has_only_one_worker() {
    let hub = hub();
    let place = (hub.pair().await, repository(&hub).await);
    adopt(&hub, Caller::User, place, "/trees/fix").await.unwrap();
    assert_eq!(adopt(&hub, Caller::User, place, "/trees/fix").await, Err("folder_in_use"));
    let (machine, repository) = place;
    hub.write(move |tx| set_repository_folder(tx, Caller::User, repository, machine, "/trees/fix"))
        .await
        .unwrap();
    let direct = NewWorkspace { repository: Some(repository), direct: true, ..NewWorkspace::default() };
    assert_eq!(create(&hub, machine, direct).await.unwrap_err().code(), "folder_in_use");
}

#[tokio::test]
async fn only_the_user_can_give_a_folder_away() {
    let hub = hub();
    let place = (hub.pair().await, repository(&hub).await);
    assert_eq!(adopt(&hub, an_agent(), place, "/home/me").await, Err("user_only"));
    assert_eq!(adopt(&hub, Caller::User, place, "trees").await, Err("invalid_folder"));
}

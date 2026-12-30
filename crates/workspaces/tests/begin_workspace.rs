use crate::support::{hub, load, repository};
use huxflux_policy::Caller;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, WorkspacePrepared};
use huxflux_workspaces::{
    EarlierWork, WorkspaceState, add_repository, begin_workspace, plan_workspace, set_repository_folder,
};

#[tokio::test]
async fn it_begins_with_the_earlier_work_and_only_once() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let work = EarlierWork {
        repository: Some(repository),
        line: Some("new".into()),
        from: Some("old".into()),
        base: Some("main".into()),
    };
    let id = hub.write(move |tx| plan_workspace(tx, Caller::User, machine, work)).await.unwrap();
    for _ in 0..2 {
        hub.write(move |tx| begin_workspace(tx, id)).await.unwrap();
    }
    let mut runner = hub.connect(machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    let lines = (prepare.line.as_deref(), prepare.from.as_deref(), prepare.base.as_deref());
    assert_eq!(lines, (Some("new"), Some("old"), Some("main")));
    assert!(!prepare.direct);
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Ready);
    hub.write(move |tx| begin_workspace(tx, id)).await.unwrap();
    let kinds = hub.events_about(&format!("workspace:{id}")).await;
    assert_eq!(kinds, ["workspace.planned", "workspace.created", "workspace.ready"]);
}

#[tokio::test]
async fn it_can_begin_once_the_repository_has_a_place() {
    let hub = hub();
    let machine = hub.pair().await;
    let repository = hub.write(|tx| add_repository(tx, Caller::User, "app", None)).await.unwrap();
    let work = EarlierWork { repository: Some(repository), ..EarlierWork::default() };
    let id = hub.write(move |tx| plan_workspace(tx, Caller::User, machine, work)).await.unwrap();
    let nowhere = hub.write(move |tx| begin_workspace(tx, id)).await;
    assert_eq!(nowhere.unwrap_err().code(), "repository_not_on_machine");
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Planned);
    hub.write(move |tx| set_repository_folder(tx, Caller::User, repository, machine, "/app")).await.unwrap();
    hub.write(move |tx| begin_workspace(tx, id)).await.unwrap();
    assert_eq!(load(&hub, id).await.state, WorkspaceState::Preparing);
}

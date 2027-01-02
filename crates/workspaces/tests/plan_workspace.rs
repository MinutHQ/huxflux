use crate::support::{an_agent, create, hub, load, on_line, repository};
use huxflux_policy::Caller;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace};
use huxflux_workspaces::{EarlierWork, WorkspaceState, plan_workspace, remove_workspace};

#[tokio::test]
async fn nothing_happens_on_the_machine_but_the_line_is_taken() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let work = move || EarlierWork {
        repository: Some(repository),
        line: Some("a".into()),
        from: Some("old".into()),
        base: Some("main".into()),
    };
    let first = hub.write(move |tx| plan_workspace(tx, Caller::User, machine, work())).await.unwrap();
    let second = hub.write(move |tx| plan_workspace(tx, Caller::User, machine, work())).await.unwrap();
    let known = load(&hub, second).await;
    assert_eq!((known.state, known.line.as_deref()), (WorkspaceState::Planned, Some("a-2")));

    hub.write(move |tx| remove_workspace(tx, Caller::User, first, false)).await.unwrap();
    assert_eq!(load(&hub, first).await.state, WorkspaceState::Removed);
    // The first command is about another workspace, and the line is free again.
    create(&hub, machine, on_line(repository, "a")).await.unwrap();
    let (_, prepare) = hub.connect(machine).await.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(prepare.line.as_deref(), Some("a"));
}

#[tokio::test]
async fn only_the_user_brings_earlier_work() {
    let hub = hub();
    let machine = hub.pair().await;
    let plan = hub.write(move |tx| plan_workspace(tx, an_agent(), machine, EarlierWork::default())).await;
    assert_eq!(plan.unwrap_err().code(), "user_only");
}

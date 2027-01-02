use crate::support::{create, hub, on_line, repository};
use huxflux_kernel::{AgentId, MachineId, ProjectId, WorkspaceId};
use huxflux_policy::{Attempted, Caller, Decision, Level, Scope, Subject, set_level};
use huxflux_protocol::{MERGE, Merge, MergeDone, PREPARE_WORKSPACE, PrepareWorkspace, WorkspacePrepared};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{NewMerge, NewWorkspace, merge_work, project_lines, set_project_line};

async fn prepared(hub: &Hub, machine: MachineId, runner: &mut Runner, new: NewWorkspace) -> WorkspaceId {
    let id = create(hub, machine, new).await.unwrap();
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
    id
}

async fn merge(
    hub: &Hub,
    id: WorkspaceId,
    project: ProjectId,
    into: &str,
) -> Result<Attempted<huxflux_kernel::MergeId>, &'static str> {
    let caller = Caller::Agent(Subject { agent: AgentId::generate(), project: Some(project) });
    let new = NewMerge { into: into.into(), revision: Some("r1".into()), start: None };
    let merged = hub.write(move |tx| merge_work(tx, caller, id, new, vec![])).await;
    merged.map_err(|error| error.code())
}

#[tokio::test]
async fn work_comes_together_in_the_line_of_the_project() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let (project, other) = (ProjectId::generate(), ProjectId::generate());
    for line in ["huxflux/together", "a later name"] {
        hub.write(move |tx| set_project_line(tx, project, repository, line)).await.unwrap();
    }
    let mut runner = hub.connect(machine).await;
    let new = |line| NewWorkspace { project: Some(project), base: None, ..on_line(repository, line) };
    let first = create(&hub, machine, new("a")).await.unwrap();
    let (command, sent) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(sent.base, None, "the line isn't there yet");
    runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;

    // Collaborative: into its own line at once, and only when told into any other.
    assert!(matches!(
        merge(&hub, first, project, "main").await,
        Ok(Attempted::NotAllowed(Decision::WaitingForUser(_)))
    ));
    assert!(matches!(
        merge(&hub, first, other, "huxflux/together").await,
        Ok(Attempted::NotAllowed(Decision::WaitingForUser(_)))
    ));
    assert!(matches!(merge(&hub, first, project, "huxflux/together").await, Ok(Attempted::Done(_))));
    let (command, sent) = runner.expect::<Merge>(MERGE).await;
    assert_eq!(sent.start.as_deref(), Some("r1"), "it begins with the first work");
    runner.done(command, &MergeDone::Merged { work: "r1".into(), revision: "r1".into() }).await;
    runner.pending().await;
    let lines = hub.read(move |connection| project_lines(connection, project)).await;
    assert_eq!((lines.len(), lines[0].machine), (1, Some(machine)));

    // Later work starts from there, unless it was told otherwise.
    create(&hub, machine, new("b")).await.unwrap();
    let base = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await.1.base;
    assert_eq!(base.as_deref(), Some("huxflux/together"));
    create(&hub, machine, NewWorkspace { base: Some("main".into()), ..new("c") }).await.unwrap();
    assert_eq!(runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await.1.base.as_deref(), Some("main"));

    let elsewhere = hub.pair().await;
    assert_eq!(create(&hub, elsewhere, new("d")).await.unwrap_err().code(), "line_elsewhere");
    let mut second = hub.connect(elsewhere).await;
    let alone = prepared(&hub, elsewhere, &mut second, on_line(repository, "e")).await;
    assert_eq!(merge(&hub, alone, project, "huxflux/together").await, Err("line_elsewhere"));
}

#[tokio::test]
async fn the_policy_has_an_action_of_its_own_for_that_line() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let project = ProjectId::generate();
    hub.write(move |tx| set_project_line(tx, project, repository, "ours")).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let id = prepared(&hub, machine, &mut runner, on_line(repository, "a")).await;
    let forbid = move |tx: &mut huxflux_store::Tx<'_>| {
        let action = huxflux_policy::Action::MergeIntegration;
        set_level(tx, Caller::User, Scope::Project(project), action, Some(Level::Never))
    };
    hub.write(forbid).await.unwrap();
    assert_eq!(merge(&hub, id, project, "ours").await, Ok(Attempted::NotAllowed(Decision::Denied)));
}

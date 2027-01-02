use huxflux_agents::{NewAgent, change_repository, create_agent, go_back, open_version, stop_agent};
use huxflux_kernel::{AgentId, RepositoryId, WorkspaceId};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{
    Change, ChangeKind, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, REMOVE_WORKSPACE, RemoveWorkspace,
    WORKSPACE_CHANGES, WorkspaceChanges,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::add_repository;

use crate::support::{as_agent, end, hub, load, new_agent, next_start, prepare, say, start, talk};

async fn repository(hub: &Hub, name: &'static str) -> RepositoryId {
    let url = format!("https://example.com/{name}.git");
    hub.write(move |tx| add_repository(tx, Caller::User, name, Some(&url))).await.unwrap()
}

async fn agent_in(hub: &Hub, repository: RepositoryId) -> (AgentId, Runner) {
    let machine = hub.pair().await;
    let new = NewAgent { repository: Some(repository), ..new_agent(machine, "worker") };
    let created = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
    let Attempted::Done(id) = created else { panic!("{created:?}") };
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    (id, runner)
}

async fn move_to(hub: &Hub, by: Caller, id: AgentId, to: RepositoryId) -> Result<(), &'static str> {
    hub.write(move |tx| change_repository(tx, by, id, to)).await.map_err(|error| error.code())
}

async fn report(runner: &mut Runner, workspace: WorkspaceId, files: &[&str]) {
    let change = |path: &&str| Change { path: (*path).into(), kind: ChangeKind::Added, lines: None };
    let files = files.iter().map(change).collect();
    let changes = WorkspaceChanges {
        workspace,
        all: true,
        files,
        gone: vec![],
        left_out: 0,
        failure: None,
        delayed: None,
    };
    runner.say(WORKSPACE_CHANGES, &changes).await;
}

#[tokio::test]
async fn it_goes_on_in_a_new_workspace_and_knows_what_was_said() {
    let hub = hub();
    let (web, api) = (repository(&hub, "web").await, repository(&hub, "api").await);
    let (id, mut runner) = agent_in(&hub, web).await;
    let old = load(&hub, id).await.workspace;
    say(&hub, id, "first").await;
    let turn = start(&mut runner, "first").await;
    assert_eq!(move_to(&hub, Caller::User, id, api).await, Err("agent_busy"));
    end(&mut runner, turn, Outcome::Finished).await;
    runner.pending().await;

    move_to(&hub, Caller::User, id, api).await.unwrap();
    let (command, sent) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(sent.repository.unwrap().id, api);
    let (_, removed) = runner.expect::<RemoveWorkspace>(REMOVE_WORKSPACE).await;
    assert_eq!((removed.workspace, removed.discard_changes), (old, false));
    assert_eq!(load(&hub, id).await.workspace, sent.workspace);
    runner.done(command, &huxflux_protocol::WorkspacePrepared { folder: "/w/2".into() }).await;
    let (_, next) = next_start(&mut runner).await;
    assert!(next.message.text.contains("another repository: api"), "{}", next.message.text);
    assert_eq!((next.folder.as_str(), next.session, next.handover), ("/w/2", None, true));
}

#[tokio::test]
async fn before_its_first_turn_only_the_place_changes() {
    let hub = hub();
    let (web, api) = (repository(&hub, "web").await, repository(&hub, "api").await);
    let (id, mut runner) = agent_in(&hub, web).await;
    move_to(&hub, Caller::User, id, web).await.unwrap();
    assert_eq!(runner.pending().await, [], "it is there already");
    move_to(&hub, Caller::User, id, api).await.unwrap();
    say(&hub, id, "first").await;
    prepare(&mut runner).await;
    runner.expect::<RemoveWorkspace>(REMOVE_WORKSPACE).await;
    start(&mut runner, "first").await;
}

#[tokio::test]
async fn work_is_never_left_behind() {
    let hub = hub();
    let (web, api) = (repository(&hub, "web").await, repository(&hub, "api").await);
    let (id, mut runner) = agent_in(&hub, web).await;
    let workspace = load(&hub, id).await.workspace;
    report(&mut runner, workspace, &["new.rs"]).await;
    runner.pending().await;
    assert_eq!(move_to(&hub, Caller::User, id, api).await, Err("has_changes"));
    report(&mut runner, workspace, &[]).await;
    runner.pending().await;
    assert_eq!(move_to(&hub, as_agent(id), id, api).await, Err("user_only"));
    assert_eq!(move_to(&hub, Caller::User, id, RepositoryId::generate()).await, Err("repository_not_found"));
    assert_eq!(load(&hub, id).await.workspace, workspace);
    move_to(&hub, Caller::User, id, api).await.unwrap();
}

#[tokio::test]
async fn going_back_later_never_uses_a_session_of_the_old_folder() {
    let hub = hub();
    let (web, api) = (repository(&hub, "web").await, repository(&hub, "api").await);
    let (id, mut runner) = agent_in(&hub, web).await;
    talk(&hub, &mut runner, id, "one").await;
    let (second, _) = talk(&hub, &mut runner, id, "two").await;
    let left = hub.write(move |tx| go_back(tx, Caller::User, id, second, false)).await.unwrap().unwrap();
    move_to(&hub, Caller::User, id, api).await.unwrap();
    hub.write(move |tx| stop_agent(tx, Caller::User, id)).await.unwrap();
    prepare(&mut runner).await;
    runner.expect::<RemoveWorkspace>(REMOVE_WORKSPACE).await;
    hub.write(move |tx| open_version(tx, Caller::User, id, left, false)).await.unwrap();
    say(&hub, id, "three").await;
    let (_, next) = next_start(&mut runner).await;
    assert_eq!((next.session, next.fork_at, next.handover), (None, None, true));
}

use std::collections::{BTreeMap, BTreeSet};

use crate::support::{User, call, hub, load, new_project, react, repository, run};
use huxflux_access::{Rights, add_connection};
use huxflux_agents::{Choices, agent, reach};
use huxflux_kernel::{AgentId, MachineId, ProjectId};
use huxflux_policy::{Caller, Preset};
use huxflux_profiles::Access;
use huxflux_projects::{
    NewLeader, NewProject, ProjectLeader, ProjectState, create_project, move_project, set_leader,
};
use huxflux_protocol::{AccessLevel, Browser, RunsIn};
use huxflux_testkit::Hub;
use serde_json::json;

const SANDBOX: Access = Access {
    runs_in: RunsIn::LocalSandbox,
    level: AccessLevel::Limited,
    profile: None,
    browser: Browser::None,
};

fn rights(machine: MachineId, projects: bool) -> Rights {
    Rights {
        repositories: BTreeSet::new(),
        machines: BTreeSet::from([machine]),
        harnesses: BTreeSet::from(["claude".into()]),
        access: SANDBOX,
        workers: 2,
        tokens: 100,
        projects,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    }
}

async fn named(hub: &Hub, name: &'static str, rights: Rights) -> Caller {
    Caller::Outside(run(hub, move |tx| add_connection(tx, User, name, None, rights)).await.unwrap().0)
}

async fn connect(hub: &Hub, machine: MachineId, projects: bool) -> Caller {
    named(hub, "planner", rights(machine, projects)).await
}

fn wanted(machine: MachineId) -> NewProject {
    let leader = ProjectLeader::New(NewLeader {
        account: None,
        harness: "claude".into(),
        machine,
        repository: None,
        base: None,
        settings: BTreeMap::new(),
    });
    NewProject { tokens: Some(100), gates: Vec::new(), ..new_project(leader, Some(2)) }
}

async fn create(hub: &Hub, caller: Caller, new: NewProject) -> Result<ProjectId, &'static str> {
    run(hub, move |tx| create_project(tx, caller, new)).await
}

#[tokio::test]
async fn a_project_needs_the_right_and_stays_within_it() {
    let hub = hub().await;
    let machine = hub.pair().await;
    let not_allowed = connect(&hub, machine, false).await;
    assert_eq!(create(&hub, not_allowed, wanted(machine)).await, Err("projects_not_allowed"));
    let me = connect(&hub, machine, true).await;
    let new = || wanted(machine);
    for (wrong, expected) in [
        (NewProject { workers: Some(3), ..new() }, "too_many_workers"),
        (NewProject { workers: None, ..new() }, "too_many_workers"),
        (NewProject { tokens: Some(101), ..new() }, "too_many_tokens"),
        (NewProject { tokens: None, ..new() }, "too_many_tokens"),
        (NewProject { preset: Some(Preset::Autonomous), ..new() }, "user_only"),
        (NewProject { access: Some(Access::default()), ..new() }, "user_only"),
        (
            NewProject { choices: Choices { note: Some("x".into()), ..Choices::default() }, ..new() },
            "user_only",
        ),
        (NewProject { leader: ProjectLeader::Agent { agent: AgentId::generate() }, ..new() }, "user_only"),
    ] {
        assert_eq!(create(&hub, me, wrong).await, Err(expected));
    }
    let id = create(&hub, me, new()).await.unwrap();
    let project = load(&hub, id).await;
    assert_eq!((project.state, project.created_by), (ProjectState::Active, me.name()));
    let leader = project.leader;
    let Caller::Outside(connection) = me else { panic!() };
    let known = hub.read(move |read| agent(read, leader)).await;
    assert_eq!(known.connection, Some(connection));
    let limits = hub.read(move |read| reach(read, leader)).await;
    assert_eq!(limits.runs_in, RunsIn::LocalSandbox);
}

#[tokio::test]
async fn its_leader_starts_workers_for_it_and_only_where_it_may() {
    let hub = hub().await;
    let machine = hub.pair().await;
    let me = connect(&hub, machine, true).await;
    let id = create(&hub, me, wanted(machine)).await.unwrap();
    react(&hub).await;
    repository(&hub).await;
    let leader = load(&hub, id).await.leader;
    let far = json!({ "message": "Go", "repository": "app" });
    assert_eq!(call(&hub, leader, "start_worker", far).await, "repository_not_allowed");
    let other = json!({ "message": "Go", "harness": "codex", "reason": "It is better" });
    assert_eq!(call(&hub, leader, "start_worker", other).await, "harness_not_allowed");
    assert!(call(&hub, leader, "start_worker", json!({ "message": "Go" })).await.starts_with("Started "));
    assert_eq!(run(&hub, move |tx| set_leader(tx, me, id, leader)).await, Err("user_only"));
}

#[tokio::test]
async fn it_closes_its_own_project_and_changes_nothing_else() {
    let hub = hub().await;
    let machine = hub.pair().await;
    let (me, other) = (connect(&hub, machine, true).await, named(&hub, "other", rights(machine, true)).await);
    let id = create(&hub, me, wanted(machine)).await.unwrap();
    let of_user = create(&hub, User, wanted(machine)).await.unwrap();
    let to = async |by, id, state| run(&hub, move |tx| move_project(tx, by, id, state)).await;
    assert_eq!(to(other, id, ProjectState::Closed).await, Err("project_not_found"));
    assert_eq!(to(me, of_user, ProjectState::Closed).await, Err("project_not_found"));
    assert_eq!(to(me, id, ProjectState::Paused).await, Err("user_only"));
    to(me, id, ProjectState::Closed).await.unwrap();
    assert_eq!(load(&hub, id).await.state, ProjectState::Closed);
    assert_eq!(to(me, id, ProjectState::Active).await, Err("user_only"));
}

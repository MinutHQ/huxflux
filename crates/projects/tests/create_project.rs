use crate::support::{Team, User, hub, load, new_project, run, worker};
use huxflux_kernel::{ProjectId, Result};
use huxflux_policy::{Action, Caller, Level, Preset, Subject, level_for};
use huxflux_projects::{Attention, NewProject, ProjectLeader, ProjectState, create_project, projects};
use huxflux_testkit::Hub;
use huxflux_tools::{Role, role};
use serde_json::json;

async fn create(hub: &Hub, caller: Caller, new: NewProject) -> std::result::Result<ProjectId, &'static str> {
    run(hub, move |tx| create_project(tx, caller, new)).await
}

#[tokio::test]
async fn with_limits_the_leader_can_start_workers_at_once() {
    let mut team = Team::with(|new| NewProject { preset: Some(Preset::Autonomous), ..new }).await;
    let project = team.load().await;
    assert_eq!((project.state, project.needs_attention), (ProjectState::Active, None));
    assert_eq!((project.workers, project.tokens, project.agents), (Some(2), None, vec![team.leader]));
    let subject = Subject { agent: team.leader, project: Some(team.id) };
    let level = team.hub.read(move |connection| level_for(connection, subject, Action::MergeMain)).await;
    assert_eq!(level, Level::Always, "the preset counts for its agents");
    assert!(team.call("start_worker", json!({ "message": "Go" })).await.starts_with("Started "));
    team.prepare().await;
    let events = team.hub.events_about(&format!("project:{}", team.id)).await;
    assert_eq!(events.iter().filter(|kind| kind.starts_with("project.")).count(), 1, "{events:?}");
}

#[tokio::test]
async fn without_limits_the_leader_can_only_plan() {
    let mut team = Team::new(None).await;
    assert_eq!(team.load().await.state, ProjectState::Draft);
    assert_eq!(team.call("start_worker", json!({ "message": "Go" })).await, "project_full");
    team.planned("Plan it").await;
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn an_agent_that_leads_keeps_its_conversation_and_can_lead_only_one() {
    let hub = hub().await;
    let agent = worker(&hub, hub.pair().await, None).await;
    let new = || new_project(ProjectLeader::Agent { agent }, Some(1));
    assert_eq!(create(&hub, Caller::Agent(Subject { agent, project: None }), new()).await, Err("user_only"));
    let id = create(&hub, User, new()).await.unwrap();
    assert_eq!(load(&hub, id).await.leader, agent);
    assert_eq!(hub.read(move |connection| role(connection, agent)).await, (Role::Leader, Some(id)));
    assert_eq!(create(&hub, User, new()).await, Err("other_project"));
    let mistake = NewProject { goal: " ".into(), ..new() };
    assert_eq!(create(&hub, User, mistake).await, Err("invalid_goal"));
    assert_eq!(hub.read(|connection| Ok(projects(connection)?.len())).await, 1, "nothing half done");
}

#[tokio::test]
async fn a_leader_whose_workspace_is_gone_needs_the_user() -> Result<()> {
    let team = Team::new(Some(1)).await;
    let workspace = team.workspace(team.leader).await;
    team.hub.write(move |tx| huxflux_workspaces::remove_workspace(tx, User, workspace, true)).await?;
    assert_eq!(team.load().await.needs_attention, Some(Attention::LeaderGone));
    Ok(())
}

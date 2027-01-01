use crate::support::{Team, User, hub, load, new_project, run, worker};
use huxflux_agents::{reach, transcript};
use huxflux_kernel::{LinkKind, ProjectId, Result};
use huxflux_policy::{Action, Caller, Level, Preset, Scope, Subject, level_for};
use huxflux_profiles::{Access, set_access};
use huxflux_projects::{
    Attention, NewProject, ProjectChange, ProjectLeader, ProjectState, change_project, create_project,
    projects,
};
use huxflux_protocol::{AccessLevel, Browser, RunsIn};
use huxflux_testkit::Hub;
use huxflux_tools::{Role, members, role};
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

#[tokio::test]
async fn everyone_in_it_has_the_limits_of_the_project() {
    let full =
        Access { runs_in: RunsIn::Machine, level: AccessLevel::Full, profile: None, browser: Browser::None };
    let team = Team::with(|new| NewProject { access: Some(full), ..new }).await;
    assert!(team.call("start_worker", json!({ "message": "Go" })).await.starts_with("Started "));
    let id = team.id;
    let offline = Some(Access {
        runs_in: RunsIn::LocalSandbox,
        level: AccessLevel::Limited,
        profile: None,
        browser: Browser::None,
    });
    run(&team.hub, move |tx| set_access(tx, User, Scope::Project(id), offline)).await.unwrap();
    let members = team.hub.read(move |connection| members(connection, id)).await;
    assert_eq!(members.len(), 2);
    for (agent, _) in members {
        let limits = team.hub.read(move |connection| reach(connection, agent)).await;
        assert_eq!(limits.runs_in, RunsIn::LocalSandbox, "a change reaches the leader too");
    }
}

/// About 150 tokens. The rest is up to the user.
#[tokio::test]
async fn a_leader_hears_little_more_than_the_goal() {
    let goal = "Everywhere";
    for workers in [None, Some(2)] {
        let team = Team::new(workers).await;
        let leader = team.leader;
        let entries = team.hub.read(move |connection| transcript(connection, leader, None, 10)).await;
        let heard = entries.last().unwrap().content["text"].as_str().unwrap();
        assert!(heard.contains(goal) && heard.len() - goal.len() < 600, "{} letters: {heard}", heard.len());
    }
}

#[tokio::test]
async fn a_project_knows_the_ticket_that_it_is_about() {
    let ticket = "https://linear.app/acme/issue/WEB-1/dark-mode";
    let team = Team::with(|new| NewProject { goal: format!("Finish {ticket}"), ..new }).await;
    let link = async || team.load().await.link.map(|link| (link.kind, link.id));
    assert_eq!(link().await, Some((LinkKind::Linear, Some("WEB-1".into()))));
    let id = team.id;
    let change = async |link: &str| {
        let change = ProjectChange { link: Some(link.into()), ..ProjectChange::default() };
        run(&team.hub, move |tx| change_project(tx, User, id, &change)).await
    };
    change("https://example.com/").await.unwrap();
    assert_eq!(link().await, Some((LinkKind::Other, None)));
    change("").await.unwrap();
    assert_eq!(link().await, None);
    assert_eq!(change("file:///etc").await, Err("invalid_link"));
}

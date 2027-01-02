use crate::support::{Team, User, caller, run};
use huxflux_policy::{Action, Caller, Level, Preset, Scope, Subject, level_for, set_level};
use huxflux_projects::{ProjectChange, change_project};
use serde_json::json;

async fn change(team: &Team, by: Caller, change: ProjectChange) -> Result<(), &'static str> {
    let id = team.id;
    run(&team.hub, move |tx| change_project(tx, by, id, &change)).await
}

#[tokio::test]
async fn new_limits_count_at_once_and_wake_nobody() {
    let mut team = Team::new(Some(1)).await;
    team.planned("1").await;
    team.planned("2").await;
    team.hire(1).await;
    assert_eq!(team.call("start_worker", json!({ "task": 2 })).await, "project_full");
    let more = ProjectChange { workers: Some(2), ..ProjectChange::default() };
    let leader = caller(&team.hub, team.leader).await;
    assert_eq!(change(&team, leader, more.clone()).await, Err("user_only"));
    change(&team, User, more).await.unwrap();
    assert!(team.is_quiet().await, "the leader hears about it with the next news");
    team.hire(2).await;
    let zero = ProjectChange { workers: Some(0), ..ProjectChange::default() };
    assert_eq!(change(&team, User, zero).await, Err("invalid_limits"));
}

#[tokio::test]
async fn the_leader_hears_a_new_goal_together_with_quiet_news() {
    let mut team = Team::new(Some(1)).await;
    change(&team, User, ProjectChange { tokens: Some(9), ..ProjectChange::default() }).await.unwrap();
    change(&team, User, ProjectChange { goal: Some("Less".into()), ..ProjectChange::default() })
        .await
        .unwrap();
    assert_eq!(
        team.hear(team.leader).await,
        "News from the project:\n- The user changed the limits: 1 worker at once, 9 tokens.\n\
         - The user changed the goal of the project: Less\n\nNothing else is planned or running."
    );
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn choosing_the_same_preset_again_resets_single_rules() {
    let team = Team::new(Some(1)).await;
    let preset = || ProjectChange { preset: Some(Preset::Autonomous), ..ProjectChange::default() };
    change(&team, User, preset()).await.unwrap();
    let scope = Scope::Project(team.id);
    let never = move |tx: &mut huxflux_store::Tx<'_>| {
        set_level(tx, User, scope, Action::StartWorker, Some(Level::Never))
    };
    run(&team.hub, never).await.unwrap();
    change(&team, User, preset()).await.unwrap();
    let subject = Subject { agent: team.leader, project: Some(team.id) };
    let level = team.hub.read(move |connection| level_for(connection, subject, Action::StartWorker)).await;
    assert_eq!(level, Level::Always);
}

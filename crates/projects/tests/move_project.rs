use crate::support::{Team, User, caller, merged, run, say};
use huxflux_policy::Caller;
use huxflux_projects::{ProjectState, move_project};
use huxflux_protocol::{Outcome, STOP_TURN, StopTurn};
use huxflux_tasks::TaskState;
use serde_json::json;

async fn to(team: &Team, by: Caller, state: ProjectState) -> Result<(), &'static str> {
    let id = team.id;
    run(&team.hub, move |tx| move_project(tx, by, id, state)).await
}

#[tokio::test]
async fn while_paused_work_ends_and_merges_but_nobody_starts() {
    let mut team = Team::new(Some(2)).await;
    let id = team.planned("1").await;
    let (_, start) = team.hire(1).await;
    let leader = caller(&team.hub, team.leader).await;
    assert_eq!(to(&team, leader, ProjectState::Paused).await, Err("user_only"));
    to(&team, User, ProjectState::Paused).await.unwrap();
    team.check(id, &start, "r1", true).await;
    team.merge(merged()).await;
    assert!(team.is_quiet().await, "the leader costs nothing while it is paused");
    assert_eq!(team.state(id).await, TaskState::Done);

    to(&team, User, ProjectState::Active).await.unwrap();
    let heard = team.hear(team.leader).await;
    assert!(heard.starts_with("#1 \"1\" is done and its work is merged into "), "{heard}");
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn closing_stops_everyone_and_keeps_everything_for_later() {
    let mut team = Team::new(Some(2)).await;
    team.planned("1").await;
    let (agent, start) = team.hire(1).await;
    to(&team, User, ProjectState::Closed).await.unwrap();
    let (command, stop) = team.runner.expect::<StopTurn>(STOP_TURN).await;
    assert_eq!(stop.turn, start.turn);
    team.runner.done(command, &()).await;
    team.end(&start, Outcome::Stopped).await;
    say(&team.hub, User, agent, "Go on").await;
    assert!(team.is_quiet().await);
    assert_eq!(team.call("merge", json!({ "task": 1 })).await, "project_not_active");
    let wanted = json!({ "name": "a", "goal": "b", "workers": 2 });
    assert_eq!(team.call("start_project", wanted).await, "project_closed");

    to(&team, User, ProjectState::Active).await.unwrap();
    assert_eq!(team.start(agent).await.message.text, "Go on");
}

#[tokio::test]
async fn a_draft_starts_only_with_limits() {
    let team = Team::new(None).await;
    assert_eq!(to(&team, User, ProjectState::Active).await, Err("limits_missing"));
    assert_eq!(to(&team, User, ProjectState::Paused).await, Err("wrong_state"));
    to(&team, User, ProjectState::Closed).await.unwrap();
    assert_eq!(to(&team, User, ProjectState::Active).await, Err("limits_missing"));
    let id = team.id;
    let change = huxflux_projects::ProjectChange { workers: Some(1), ..Default::default() };
    run(&team.hub, move |tx| huxflux_projects::change_project(tx, User, id, &change)).await.unwrap();
    to(&team, User, ProjectState::Active).await.unwrap();
    assert_eq!(team.load().await.state, ProjectState::Active);
}

use crate::support::{Team, User, caller, run};
use huxflux_policy::{Action, Caller, Level, Preset, Subject, level_for};
use huxflux_projects::{Attention, ProjectChange, ProjectState, ProposalAnswer, answer_proposal};
use serde_json::json;

async fn answer(team: &Team, by: Caller, answer: ProposalAnswer) -> Result<(), &'static str> {
    let id = team.id;
    run(&team.hub, move |tx| answer_proposal(tx, by, id, answer)).await
}

async fn proposed(workers: Option<u32>) -> Team {
    let team = Team::new(workers).await;
    team.call("start_project", json!({ "name": "New", "goal": "Everywhere", "workers": 4, "tokens": 9 }))
        .await;
    team
}

#[tokio::test]
async fn approving_starts_the_project_with_what_the_user_changed() {
    let mut team = proposed(None).await;
    let change =
        ProjectChange { workers: Some(2), preset: Some(Preset::Collaborative), ..ProjectChange::default() };
    let leader = caller(&team.hub, team.leader).await;
    assert_eq!(answer(&team, leader, ProposalAnswer::Approve(change.clone().into())).await, Err("user_only"));
    answer(&team, User, ProposalAnswer::Approve(change.clone().into())).await.unwrap();

    let project = team.load().await;
    assert_eq!((project.state, project.needs_attention), (ProjectState::Active, None));
    assert_eq!(
        (project.name.as_str(), project.workers, project.tokens, project.preset),
        ("New", Some(2), Some(9), Some(Preset::Collaborative))
    );
    let subject = Subject { agent: team.leader, project: Some(team.id) };
    let level = team.hub.read(move |connection| level_for(connection, subject, Action::StartWorker)).await;
    assert_eq!(level, Level::Always);
    let heard = team.hear(team.leader).await;
    assert_eq!(
        heard,
        "The user approved your proposal. Limits: 2 workers at once, 9 tokens.\n\n\
         Nothing else is planned or running."
    );
    assert_eq!(answer(&team, User, ProposalAnswer::Approve(change.into())).await, Err("no_proposal"));
}

#[tokio::test]
async fn saying_no_changes_nothing_and_the_leader_hears_why() {
    let mut team = proposed(Some(1)).await;
    let no = ProposalAnswer::Decline { comment: Some("Too expensive".into()) };
    answer(&team, User, no).await.unwrap();
    let project = team.load().await;
    assert_eq!((project.name.as_str(), project.workers, project.proposal), ("Dark mode", Some(1), None));
    let heard = team.hear(team.leader).await;
    assert!(heard.starts_with("The user did not approve your proposal. Too expensive"), "{heard}");
}

#[tokio::test]
async fn a_draft_that_was_declined_stays_one() {
    let mut team = proposed(None).await;
    assert_eq!(team.load().await.needs_attention, Some(Attention::Proposal));
    answer(&team, User, ProposalAnswer::Decline { comment: None }).await.unwrap();
    assert_eq!(team.load().await.state, ProjectState::Draft);
    assert_eq!(team.hear(team.leader).await, "The user did not approve your proposal.");
    assert_eq!(team.call("start_worker", json!({ "message": "Go" })).await, "project_full");
}

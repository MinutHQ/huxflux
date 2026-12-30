use crate::support::{User, World, one};
use huxflux_agents::Choices;
use huxflux_attention::Kind;
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_projects::{
    NewProject, ProjectChange, ProjectLeader, ProjectState, Proposal, ProposalAnswer, answer_proposal,
    create_project, move_project, start_project,
};
use huxflux_protocol::{Outcome, TURN_TOKENS, TokenUse, TurnTokens};
use huxflux_workspaces::remove_workspace;

#[tokio::test]
async fn a_project_is_listed_while_it_needs_the_user() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let turn = world.start(ann).await;
    let proposal = Proposal {
        name: "Dark mode".into(),
        goal: "Everywhere".into(),
        workers: 1,
        tokens: Some(10),
        uses: Vec::new(),
    };
    let caller = Caller::Agent(Subject { agent: ann, project: None });
    let Attempted::Done((id, _)) = world.run(move |tx| start_project(tx, caller, &proposal)).await else {
        panic!("it should be proposed")
    };
    assert_eq!(world.listed().await, one(Kind::Proposal, "Dark mode", "Its leader waits for your answer."));
    let need = world.needs().await.remove(0);
    assert_eq!((need.project, need.answer_at), (Some(id), Some(format!("/v1/projects/{id}/proposal"))));
    let approve = ProposalAnswer::Approve(ProjectChange::default());
    world.run(move |tx| answer_proposal(tx, User, id, approve)).await;
    assert_eq!(world.needs().await, []);

    world.runner.say(TURN_TOKENS, &TurnTokens { turn, used: TokenUse::of(10, Some(0)) }).await;
    assert_eq!(world.listed().await[0].0, Kind::TokensUsedUp);
    let workspace = world.hub.read(move |connection| huxflux_agents::agent(connection, ann)).await.workspace;
    world.run(move |tx| remove_workspace(tx, User, workspace, true)).await;
    assert_eq!(world.listed().await, one(Kind::Stuck, "Dark mode", "Its leader was removed."));
    world.run(move |tx| move_project(tx, User, id, ProjectState::Closed)).await;
    assert_eq!(world.needs().await, []);
}

#[tokio::test]
async fn a_project_that_is_done_waits_for_the_user_to_look() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let new = NewProject {
        name: "Dark mode".into(),
        goal: "Everywhere".into(),
        leader: ProjectLeader::Agent { agent: ann },
        workers: Some(1),
        tokens: None,
        preset: None,
        gates: Vec::new(),
        choices: Choices::default(),
        access: None,
    };
    let id = world.run(move |tx| create_project(tx, User, new)).await;
    let turn = world.started().await;
    world.end(turn, Outcome::Finished).await;
    // Projects decide when that is, and test it. Here it only has to be shown.
    let reach = "UPDATE projects SET reached_at_ms = 5";
    world.run(move |tx| Ok(tx.connection().execute(reach, [])?)).await;
    let text = "All its tasks are done. Look at the result, then close it or say what comes next.";
    assert_eq!(world.listed().await, one(Kind::GoalReached, "Dark mode", text));
    let need = world.needs().await.remove(0);
    assert_eq!(need.key, format!("{id}:goal_reached:5"));
    assert_eq!(need.answer_at, Some(format!("/v1/projects/{id}/state")));
    world.run(move |tx| move_project(tx, User, id, ProjectState::Closed)).await;
    assert_eq!(world.needs().await, []);
}

use crate::support::{Team, User, call, caller, react, run, worker};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_projects::{NewProject, ProjectChange, change_project, set_leader};
use huxflux_protocol::{Outcome, TURN_TOKENS, TokenUse, TurnTokens};
use huxflux_tools::{Role, role};
use serde_json::json;

async fn lead(team: &Team, by: Caller, agent: AgentId) -> Result<(), &'static str> {
    let id = team.id;
    run(&team.hub, move |tx| set_leader(tx, by, id, agent)).await
}

#[tokio::test]
async fn a_worker_takes_over_and_the_old_leader_becomes_one() {
    let mut team = Team::new(Some(2)).await;
    team.planned("1").await;
    let (agent, start) = team.hire(1).await;
    let leader = caller(&team.hub, team.leader).await;
    assert_eq!(lead(&team, leader, agent).await, Err("user_only"));
    lead(&team, User, agent).await.unwrap();
    let old = team.leader;
    let roles = team.hub.read(move |connection| Ok((role(connection, old)?.0, role(connection, agent)?.0)));
    assert_eq!(roles.await, (Role::Worker, Role::Leader));
    assert_eq!(team.load().await.leader, agent);
    assert_eq!(call(&team.hub, old, "get_project", json!({})).await, "leaders_only");
    assert_eq!(lead(&team, User, agent).await, Err("already_leader"));

    team.end(&start, Outcome::Finished).await;
    let heard = team.hear(agent).await;
    assert!(heard.starts_with("You lead the project \"Dark mode\" from now on.\n\nEverywhere"), "{heard}");
}

#[tokio::test]
async fn news_that_the_old_leader_has_not_received_goes_to_the_new_one() {
    let mut team = Team::with(|new| NewProject { tokens: Some(10), ..new }).await;
    let other = worker(&team.hub, team.machine, None).await;
    team.prepare().await;
    team.planned("1").await;
    let (_, start) = team.hire(1).await;
    // The warning waits as a message, because nobody may start any more.
    team.runner.say(TURN_TOKENS, &TurnTokens { turn: start.turn, used: TokenUse::of(10, Some(0)) }).await;
    react(&team.hub).await;
    lead(&team, User, other).await.unwrap();
    let id = team.id;
    let more = ProjectChange { tokens: Some(1000), ..ProjectChange::default() };
    run(&team.hub, move |tx| change_project(tx, User, id, &more)).await.unwrap();
    react(&team.hub).await;
    let heard = team.hear(other).await;
    assert!(heard.contains("- The project has used 10 of its 10 tokens."), "{heard}");
    assert!(heard.contains("- You lead the project"), "{heard}");
}

#[tokio::test]
async fn an_agent_of_another_project_can_not_take_over() {
    let team = Team::new(Some(1)).await;
    let other = worker(&team.hub, team.machine, None).await;
    let wanted = json!({ "name": "Mine", "goal": "Other", "workers": 1 });
    assert!(call(&team.hub, other, "start_project", wanted).await.starts_with("Proposed."));
    assert_eq!(lead(&team, User, other).await, Err("other_project"));
}

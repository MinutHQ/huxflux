use crate::support::{Team, User, call, hub, run, worker};
use huxflux_kernel::AgentId;
use huxflux_policy::{Action, Level, Scope, set_level};
use huxflux_projects::{Attention, ProjectState, Proposal, projects, start_project};
use huxflux_testkit::Hub;
use huxflux_tools::{Role, role};
use serde_json::{Value, json};

fn wanted() -> Value {
    json!({ "name": "Dark mode", "goal": "Everywhere", "workers": 3, "tokens": 500 })
}

async fn may(hub: &Hub, level: Level) {
    let set = move |tx: &mut huxflux_store::Tx<'_>| {
        set_level(tx, User, Scope::Default, Action::StartProject, Some(level))
    };
    run(hub, set).await.unwrap();
}

async fn propose(hub: &Hub, agent: AgentId, wanted: Value) -> String {
    call(hub, agent, "start_project", wanted).await
}

#[tokio::test]
async fn a_worker_leads_the_project_that_it_proposes_but_starts_nobody_yet() {
    let hub = hub().await;
    let agent = worker(&hub, hub.pair().await, None).await;
    may(&hub, Level::Ask).await;
    assert!(propose(&hub, agent, wanted()).await.starts_with("Proposed."));
    let project = hub.read(projects).await.remove(0);
    let proposal = Proposal {
        name: "Dark mode".into(),
        goal: "Everywhere".into(),
        workers: 3,
        tokens: Some(500),
        uses: Vec::new(),
    };
    assert_eq!((project.leader, project.proposal), (agent, Some(proposal)));
    assert_eq!(
        (project.state, project.workers, project.needs_attention),
        (ProjectState::Draft, None, Some(Attention::Proposal))
    );
    assert_eq!(call(&hub, agent, "start_worker", json!({ "message": "Go" })).await, "project_full");
}

#[tokio::test]
async fn the_policy_decides_if_the_user_is_asked() {
    let hub = hub().await;
    let agent = worker(&hub, hub.pair().await, None).await;
    may(&hub, Level::Never).await;
    assert_eq!(propose(&hub, agent, wanted()).await, "Denied");
    assert_eq!(hub.read(move |connection| role(connection, agent)).await, (Role::Worker, None));
    may(&hub, Level::Always).await;
    assert!(propose(&hub, agent, wanted()).await.starts_with("Started."));
    let project = hub.read(projects).await.remove(0);
    assert_eq!((project.state, project.workers, project.tokens), (ProjectState::Active, Some(3), Some(500)));
    let endless = json!({ "name": "All", "goal": "All", "workers": 100 });
    let other = worker(&hub, hub.pair().await, None).await;
    let answer = propose(&hub, other, endless).await;
    assert!(answer.starts_with("Proposed."), "without a limit for tokens, the user decides: {answer}");
}

#[tokio::test]
async fn a_leader_asks_for_more_and_keeps_its_limits_until_the_answer() {
    let mut team = Team::new(Some(1)).await;
    may(&team.hub, Level::Always).await;
    let answer = team.call("start_project", wanted()).await;
    assert!(answer.starts_with("Proposed."), "it can't raise its own limits: {answer}");
    let project = team.load().await;
    assert_eq!((project.state, project.workers), (ProjectState::Active, Some(1)));
    assert_eq!(project.proposal.unwrap().workers, 3);

    team.planned("1").await;
    let (hired, _) = team.hire(1).await;
    assert_eq!(propose(&team.hub, hired, wanted()).await, "other_project", "a worker has a leader");
    let by_user = Proposal { name: "x".into(), goal: "x".into(), workers: 1, tokens: None, uses: Vec::new() };
    let refused = run(&team.hub, move |tx| start_project(tx, User, &by_user)).await;
    assert_eq!(refused.unwrap_err(), "agents_only");
}

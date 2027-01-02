use crate::support::{
    as_agent, create, end, hub, load, new_agent, next_start, prepare, ready_agent, say, send, start,
};
use huxflux_agents::{
    Delivery, Limits, NewAgent, Tokens, busy_workers, check_room, create_agent, set_limits, stop_agent,
    tokens_of_project,
};
use huxflux_kernel::{AgentId, ProjectId, TurnId};
use huxflux_policy::{Action, Attempted, Caller, Level, Scope, Subject, level_for, set_level};
use huxflux_protocol::{Outcome, TURN_TOKENS, TokenUse, TurnTokens};
use huxflux_testkit::{Hub, Runner};
use huxflux_tools::{Role, role, set_role};

const FREE: Limits = Limits { workers: None, tokens: None, paused: false };

async fn limit(hub: &Hub, project: ProjectId, limits: Limits) {
    hub.write(move |tx| set_limits(tx, project, limits)).await.unwrap();
}

async fn join(hub: &Hub, agent: AgentId, role: Role, project: ProjectId) -> Caller {
    hub.write(move |tx| set_role(tx, agent, role, Some(project))).await.unwrap();
    Caller::Agent(Subject { agent, project: Some(project) })
}

async fn use_tokens(runner: &mut Runner, turn: TurnId, new: u64) {
    runner.say(TURN_TOKENS, &TurnTokens { turn, used: TokenUse::of(new + 5, Some(5)) }).await;
}

#[tokio::test]
async fn workers_that_start_at_the_same_time_never_exceed_the_limit() {
    let hub = hub();
    let machine = hub.pair().await;
    let project = ProjectId::generate();
    let leader = create(&hub, Caller::User, machine).await;
    let caller = join(&hub, leader, Role::Leader, project).await;
    limit(&hub, project, Limits { workers: Some(3), ..FREE }).await;
    let attempt = |caller| {
        hub.write(move |tx| {
            let message = huxflux_agents::NewMessage { text: "go".into(), ..Default::default() };
            let new = NewAgent { message: Some(message), project: Some(project), ..new_agent(machine, "x") };
            create_agent(tx, caller, new)
        })
    };
    let attempts = tokio::join!(
        attempt(caller),
        attempt(caller),
        attempt(Caller::User),
        attempt(caller),
        attempt(Caller::User)
    );
    let results = <[_; 5]>::from(attempts).map(|result| result.map_err(|error| error.code()));
    let started: Vec<_> = results
        .iter()
        .filter_map(|result| match result {
            Ok(Attempted::Done(id)) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(started.len(), 3);
    assert_eq!(results.iter().filter(|result| **result == Err("project_full")).count(), 2);
    let busy = hub.read(move |connection| busy_workers(connection, project)).await;
    assert_eq!(busy.len(), 3);
    let kept = hub.read(move |connection| role(connection, started[0])).await;
    assert_eq!(kept, (Role::Worker, Some(project)), "it belongs to the project from the start");
}

#[tokio::test]
async fn a_worker_counts_only_while_it_has_work() {
    let hub = hub();
    let (worker, mut runner) = ready_agent(&hub).await;
    let project = ProjectId::generate();
    let leader = create(&hub, Caller::User, hub.pair().await).await;
    let leader = join(&hub, leader, Role::Leader, project).await;
    join(&hub, worker, Role::Worker, project).await;
    limit(&hub, project, Limits { workers: Some(1), ..FREE }).await;
    let room = |agent| hub.read(move |connection| Ok(check_room(connection, Some(project), agent).is_ok()));
    assert!(room(None).await);

    // The leader reaches a worker that it didn't start, because it leads the project.
    send(&hub, leader, worker, "first", Delivery::NextTurn).await.unwrap();
    let turn = start(&mut runner, "first").await;
    assert!(!room(None).await);
    assert!(room(Some(worker)).await, "it has its place already");
    send(&hub, leader, worker, "second", Delivery::NextTurn).await.unwrap();
    end(&mut runner, turn, Outcome::Finished).await;
    let turn = start(&mut runner, "second").await;
    assert!(!room(None).await);
    end(&mut runner, turn, Outcome::Finished).await;
    assert_eq!(runner.pending().await, [], "it has nothing left to do");
    assert!(room(None).await);

    limit(&hub, project, Limits { workers: Some(0), ..FREE }).await;
    let refused = send(&hub, leader, worker, "third", Delivery::NextTurn).await;
    assert_eq!(refused.unwrap_err().code(), "project_full");
    say(&hub, worker, "from the user").await;
    start(&mut runner, "from the user").await;
    hub.write(move |tx| stop_agent(tx, leader, worker)).await.unwrap();
}

#[tokio::test]
async fn a_paused_project_starts_no_turn_and_goes_on_where_it_was() {
    let hub = hub();
    let machine = hub.pair().await;
    let project = ProjectId::generate();
    let (first, second) =
        (create(&hub, Caller::User, machine).await, create(&hub, Caller::User, machine).await);
    for agent in [first, second] {
        join(&hub, agent, Role::Worker, project).await;
    }
    // One has a turn that waits for its workspace, and one gets a message later.
    say(&hub, first, "a").await;
    limit(&hub, project, Limits { paused: true, ..FREE }).await;
    say(&hub, second, "b").await;
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    prepare(&mut runner).await;
    assert_eq!(runner.pending().await, [], "nothing starts");
    limit(&hub, project, FREE).await;
    let mut started = [next_start(&mut runner).await.1, next_start(&mut runner).await.1];
    started.sort_by(|a, b| a.message.text.cmp(&b.message.text));
    assert_eq!(
        started.map(|start| (start.agent, start.message.text)),
        [(first, "a".to_owned()), (second, "b".to_owned())]
    );
}

#[tokio::test]
async fn no_turn_starts_once_the_tokens_are_used_up() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "alone").await;
    let turn = start(&mut runner, "alone").await;
    use_tokens(&mut runner, turn, 1000).await;
    end(&mut runner, turn, Outcome::Finished).await;

    let project = ProjectId::generate();
    join(&hub, agent, Role::Leader, project).await;
    limit(&hub, project, Limits { tokens: Some(100), ..FREE }).await;
    say(&hub, agent, "first").await;
    let turn = start(&mut runner, "first").await;
    use_tokens(&mut runner, turn, 60).await;
    use_tokens(&mut runner, turn, 60).await;
    say(&hub, agent, "second").await;
    end(&mut runner, turn, Outcome::Finished).await;
    assert_eq!(runner.pending().await, [], "also not for the leader");
    let used = hub.read(move |connection| tokens_of_project(connection, project)).await;
    assert_eq!(used, Tokens { new: 120, cached: 10 }, "what it used before doesn't count");
    assert_eq!(load(&hub, agent).await.tokens, Tokens { new: 1120, cached: 15 });
    // From a helper that is still busy after the turn.
    use_tokens(&mut runner, turn, 5).await;
    assert_eq!(load(&hub, agent).await.tokens, Tokens { new: 1125, cached: 20 });
    limit(&hub, project, Limits { tokens: Some(126), ..FREE }).await;
    start(&mut runner, "second").await;
}

#[tokio::test]
async fn a_worker_is_as_limited_as_its_leader() {
    let hub = hub();
    let machine = hub.pair().await;
    let leader = create(&hub, Caller::User, machine).await;
    let project = ProjectId::generate();
    let caller = join(&hub, leader, Role::Leader, project).await;
    let stricter = move |tx: &mut huxflux_store::Tx<'_>| {
        set_level(tx, caller, Scope::Agent(leader), Action::MergeMain, Some(Level::Never))
    };
    hub.write(stricter).await.unwrap();
    let worker = create(&hub, caller, machine).await;
    let subject = Subject { agent: worker, project: Some(project) };
    let level = hub.read(move |connection| level_for(connection, subject, Action::MergeMain)).await;
    assert_eq!(level, Level::Never);
    let refused = hub.write(move |tx| create_agent(tx, as_agent(worker), new_agent(machine, "x"))).await;
    assert_eq!(refused.unwrap_err().code(), "leaders_only");
}

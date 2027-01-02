use crate::support::{
    Player, User, after, as_agent, create, give, hub, join, load, new_worker, repository, run, titled,
    workspace_of,
};
use huxflux_agents::{Activity, Limits, agents, set_limits};
use huxflux_kernel::{AgentId, ProjectId};
use huxflux_policy::{Action, Level, Scope, set_level};
use huxflux_tasks::{Assignee, Attention, NewTask, TaskState, finish_task};
use huxflux_tools::{Role, role};
use huxflux_workspaces::remove_workspace;

#[tokio::test]
async fn a_new_worker_is_named_after_the_task_and_starts_on_it() {
    let hub = hub();
    let place = repository(&hub).await;
    let new = NewTask { text: "with care".into(), repository: Some(place), ..titled("Do it") };
    let id = create(&hub, new).await;
    let machine = hub.pair().await;
    let agent = give(&hub, User, id, new_worker(machine)).await.unwrap();
    let task = load(&hub, id).await.task;
    let worker = task.worker.unwrap();
    assert_eq!((task.state, worker.agent, worker.name.as_str()), (TaskState::Working, agent, "Do it"));
    assert_eq!(worker.activity, Some(Activity::Unreachable), "from the agent, at this moment");
    assert!(worker.line.unwrap().starts_with("huxflux/"));
    let kept = hub.read(move |connection| role(connection, agent)).await;
    assert_eq!(kept, (Role::WorkerWithTask, None));
}

#[tokio::test]
async fn the_worker_hears_the_task_and_is_missed_when_it_stops() {
    let hub = hub();
    let id = create(&hub, NewTask { text: "with care".into(), ..titled("Do it") }).await;
    let mut player = Player::on(&hub, id).await;
    assert_eq!(load(&hub, id).await.task.needs_attention, Some(Attention::WorkerStopped));

    // The same task again, now with another worker.
    let other = create(&hub, titled("Other")).await;
    let second = Player::on(&hub, other).await.agent;
    let to = |agent| Assignee::Agent { agent };
    assert_eq!(give(&hub, User, id, to(second)).await, Err("worker_busy"));
    run(&hub, move |tx| finish_task(tx, User, other)).await.unwrap();
    give(&hub, User, id, to(second)).await.unwrap();
    assert_eq!(load(&hub, id).await.task.worker.unwrap().agent, second);
    give(&hub, User, id, to(player.agent)).await.unwrap();
    let told = player.hear().await;
    assert!(told.starts_with("Do it\n\nwith care\n\nThis is a task in Huxflux."), "{told}");
}

#[tokio::test]
async fn a_task_that_waits_can_not_start() {
    let hub = hub();
    let first = create(&hub, titled("1")).await;
    let second = create(&hub, after("2", &[first])).await;
    let machine = hub.pair().await;
    assert_eq!(give(&hub, User, second, new_worker(machine)).await, Err("task_not_ready"));
    assert_eq!(hub.read(agents).await, [], "nobody was started");
    run(&hub, move |tx| finish_task(tx, User, first)).await.unwrap();
    give(&hub, User, second, new_worker(machine)).await.unwrap();
    assert_eq!(give(&hub, User, first, new_worker(machine)).await, Err("wrong_state"), "it is done");
}

#[tokio::test]
async fn an_agent_must_fit_the_task() {
    let hub = hub();
    let first = create(&hub, titled("1")).await;
    let agent = Player::on(&hub, first).await.agent;
    run(&hub, move |tx| finish_task(tx, User, first)).await.unwrap();
    let to = || Assignee::Agent { agent };
    let elsewhere = NewTask { repository: Some(repository(&hub).await), ..titled("2") };
    let elsewhere = create(&hub, elsewhere).await;
    assert_eq!(give(&hub, User, elsewhere, to()).await, Err("other_repository"));
    let project = ProjectId::generate();
    let theirs = create(&hub, NewTask { project: Some(project), ..titled("3") }).await;
    join(&hub, agent, Role::Worker, ProjectId::generate()).await;
    assert_eq!(give(&hub, User, theirs, to()).await, Err("other_project"));
    join(&hub, agent, Role::Worker, project).await;
    let workspace = workspace_of(&hub, agent).await;
    run(&hub, move |tx| remove_workspace(tx, User, workspace, true)).await.unwrap();
    assert_eq!(give(&hub, User, theirs, to()).await, Err("no_workspace"));
    let nobody = Assignee::Agent { agent: AgentId::generate() };
    assert_eq!(give(&hub, User, theirs, nobody).await, Err("agent_not_found"));
}

#[tokio::test]
async fn a_project_that_is_full_gives_out_no_more_tasks() {
    let hub = hub();
    let project = ProjectId::generate();
    let ours = || NewTask { project: Some(project), ..titled("ours") };
    let (first, second) = (create(&hub, ours()).await, create(&hub, ours()).await);
    let alone = create(&hub, titled("alone")).await;
    let idle = Player::on(&hub, alone).await.agent;
    run(&hub, move |tx| finish_task(tx, User, alone)).await.unwrap();
    let one = Limits { workers: Some(1), ..Limits::default() };
    run(&hub, move |tx| set_limits(tx, project, one)).await.unwrap();
    let machine = hub.pair().await;
    let worker = give(&hub, User, first, new_worker(machine)).await.unwrap();
    for to in [Assignee::Agent { agent: idle }, new_worker(machine)] {
        assert_eq!(give(&hub, User, second, to).await, Err("project_full"));
    }
    // It works already, so it takes no place from others.
    run(&hub, move |tx| finish_task(tx, User, first)).await.unwrap();
    give(&hub, User, second, Assignee::Agent { agent: worker }).await.unwrap();
}

#[tokio::test]
async fn only_a_leader_with_permission_starts_workers() {
    let hub = hub();
    let project = ProjectId::generate();
    let ours = || NewTask { project: Some(project), ..titled("ours") };
    let (own, other) = (create(&hub, ours()).await, create(&hub, ours()).await);
    let agent = Player::on(&hub, own).await.agent;
    let machine = hub.pair().await;
    let worker = join(&hub, agent, Role::Worker, project).await;
    assert_eq!(give(&hub, worker, other, new_worker(machine)).await, Err("not_your_task"));
    let leader = join(&hub, agent, Role::Leader, project).await;
    run(&hub, |tx| set_level(tx, User, Scope::Default, Action::StartWorker, Some(Level::Never)))
        .await
        .unwrap();
    assert_eq!(give(&hub, leader, other, new_worker(machine)).await, Err("not_allowed"));
    let task = load(&hub, other).await.task;
    assert_eq!((task.state, task.worker), (TaskState::Ready, None), "nothing changed");
    run(&hub, |tx| set_level(tx, User, Scope::Default, Action::StartWorker, Some(Level::Always)))
        .await
        .unwrap();
    let started = give(&hub, leader, other, new_worker(machine)).await.unwrap();
    let kept = hub.read(move |connection| role(connection, started)).await;
    assert_eq!(kept, (Role::WorkerWithTask, Some(project)));

    let mine = create(&hub, ours()).await;
    run(&hub, move |tx| finish_task(tx, User, own)).await.unwrap();
    give(&hub, leader, mine, Assignee::Agent { agent }).await.unwrap();
    let kept = hub.read(move |connection| role(connection, agent)).await;
    assert_eq!(kept.0, Role::Leader, "a leader with a task stays the leader");
    let alone = create(&hub, titled("alone")).await;
    assert_eq!(give(&hub, as_agent(agent), alone, new_worker(machine)).await, Err("task_not_found"));
}

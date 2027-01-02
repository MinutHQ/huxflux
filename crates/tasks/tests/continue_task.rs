use crate::support::{Player, User, as_agent, create, hub, join, run, state, titled};
use huxflux_kernel::{ProjectId, TaskId};
use huxflux_policy::Caller;
use huxflux_tasks::{NewTask, TaskState, block_task, continue_task};
use huxflux_testkit::Hub;
use huxflux_tools::Role;

async fn block(hub: &Hub, caller: Caller, id: TaskId) {
    run(hub, move |tx| block_task(tx, caller, id, "why")).await.unwrap();
}

async fn go_on(hub: &Hub, caller: Caller, id: TaskId) -> Result<(), &'static str> {
    run(hub, move |tx| continue_task(tx, caller, id, Some("Use blue"))).await
}

#[tokio::test]
async fn the_worker_gets_the_answer_and_goes_on() {
    let hub = hub();
    let id = create(&hub, titled("x")).await;
    let mut player = Player::on(&hub, id).await;
    let worker = as_agent(player.agent);
    assert_eq!(go_on(&hub, User, id).await, Err("wrong_state"));
    block(&hub, worker, id).await;
    go_on(&hub, User, id).await.unwrap();
    assert_eq!(player.hear().await, "You can go on with your task now.\n\nUse blue");
    assert_eq!(state(&hub, id).await, TaskState::Working);

    block(&hub, worker, id).await;
    go_on(&hub, worker, id).await.unwrap();
    assert!(player.is_left_alone().await, "it knows this already");
    block(&hub, User, id).await;
    assert_eq!(go_on(&hub, worker, id).await, Err("not_yours_to_solve"));
}

#[tokio::test]
async fn a_leader_solves_only_what_waits_for_it() {
    let hub = hub();
    let project = ProjectId::generate();
    let ours = || NewTask { project: Some(project), ..titled("ours") };
    let (first, second) = (create(&hub, ours()).await, create(&hub, ours()).await);
    let leader = Player::on(&hub, first).await.agent;
    let leader = join(&hub, leader, Role::Leader, project).await;
    let worker = Player::on(&hub, second).await.agent;
    let worker = join(&hub, worker, Role::WorkerWithTask, project).await;
    block(&hub, worker, second).await;
    go_on(&hub, leader, second).await.unwrap();
    block(&hub, leader, second).await;
    assert_eq!(go_on(&hub, worker, second).await, Err("not_yours_to_solve"));
    go_on(&hub, leader, second).await.unwrap();
    block(&hub, User, second).await;
    assert_eq!(go_on(&hub, leader, second).await, Err("not_yours_to_solve"));
}

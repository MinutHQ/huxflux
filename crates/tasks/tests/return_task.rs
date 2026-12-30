use crate::support::{Player, User, command, create, give, hub, load, run, state, titled, workspace_of};
use huxflux_tasks::{Assignee, NewTask, TaskState, finish_task, return_task, task_of};
use huxflux_tools::{Role, role};
use huxflux_workspaces::remove_workspace;

#[tokio::test]
async fn done_work_goes_back_to_its_worker_with_the_reason() {
    let hub = hub();
    let id = create(&hub, NewTask { gates: vec![command("a")], ..titled("Do it") }).await;
    let mut player = Player::on(&hub, id).await;
    let agent = player.agent;
    assert_eq!(run(&hub, move |tx| return_task(tx, id, "no")).await, Err("wrong_state"), "not done yet");
    player.check(&hub, id, "r1", 0).await;
    let now = || hub.read(move |connection| Ok((role(connection, agent)?.0, task_of(connection, agent)?)));
    assert_eq!(now().await, (Role::Worker, None), "it is free");

    run(&hub, move |tx| return_task(tx, id, "It conflicts.")).await.unwrap();
    assert_eq!(player.hear().await, "It conflicts.\n\nSolve this and report the task finished again.");
    assert_eq!((state(&hub, id).await, now().await), (TaskState::Working, (Role::WorkerWithTask, Some(id))));
    player.check(&hub, id, "r2", 0).await;
    assert_eq!(state(&hub, id).await, TaskState::Done);
}

#[tokio::test]
async fn a_worker_that_is_gone_or_has_other_work_does_not_get_it() {
    let hub = hub();
    let (id, other) = (create(&hub, titled("1")).await, create(&hub, titled("2")).await);
    let agent = Player::on(&hub, id).await.agent;
    run(&hub, move |tx| finish_task(tx, User, id)).await.unwrap();
    give(&hub, User, other, Assignee::Agent { agent }).await.unwrap();
    assert_eq!(run(&hub, move |tx| return_task(tx, id, "no")).await, Err("worker_busy"));
    run(&hub, move |tx| finish_task(tx, User, other)).await.unwrap();
    let workspace = workspace_of(&hub, agent).await;
    run(&hub, move |tx| remove_workspace(tx, User, workspace, true)).await.unwrap();
    assert_eq!(run(&hub, move |tx| return_task(tx, id, "no")).await, Err("worker_busy"));
    assert_eq!(load(&hub, id).await.task.state, TaskState::Done);
    let nobody = create(&hub, titled("3")).await;
    run(&hub, move |tx| finish_task(tx, User, nobody)).await.unwrap();
    assert_eq!(run(&hub, move |tx| return_task(tx, nobody, "no")).await, Err("no_worker"));
}

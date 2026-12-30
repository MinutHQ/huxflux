use crate::support::{Player, User, create, hub, join, run, titled, titles};
use huxflux_kernel::ProjectId;
use huxflux_tasks::{NewTask, order_task};
use huxflux_tools::Role;

#[tokio::test]
async fn a_task_moves_before_another_one_or_to_the_end() {
    let hub = hub();
    let mut ids = Vec::new();
    for title in ["a", "b", "c", "d"] {
        ids.push(create(&hub, titled(title)).await);
    }
    let (a, b, d) = (ids[0], ids[1], ids[3]);
    for (id, before, expected) in [
        (d, Some(b), ["a", "d", "b", "c"]),
        (a, Some(b), ["d", "a", "b", "c"]),
        (d, None, ["a", "b", "c", "d"]),
        (a, Some(a), ["a", "b", "c", "d"]),
    ] {
        run(&hub, move |tx| order_task(tx, User, id, before)).await.unwrap();
        assert_eq!(titles(&hub).await, expected);
    }
    assert_eq!(hub.events_about(&format!("task:{a}")).await, ["task.created", "task.moved"]);
}

#[tokio::test]
async fn a_leader_orders_only_its_own_project() {
    let hub = hub();
    let project = ProjectId::generate();
    let ours = create(&hub, NewTask { project: Some(project), ..titled("ours") }).await;
    let theirs = create(&hub, titled("theirs")).await;
    let agent = Player::on(&hub, ours).await.agent;
    let worker = join(&hub, agent, Role::Worker, project).await;
    assert_eq!(run(&hub, move |tx| order_task(tx, worker, ours, None)).await, Err("not_your_task"));
    let leader = join(&hub, agent, Role::Leader, project).await;
    assert_eq!(run(&hub, move |tx| order_task(tx, leader, ours, Some(theirs))).await, Err("task_not_found"));
    run(&hub, move |tx| order_task(tx, leader, ours, None)).await.unwrap();
    assert_eq!(titles(&hub).await, ["theirs", "ours"]);
}

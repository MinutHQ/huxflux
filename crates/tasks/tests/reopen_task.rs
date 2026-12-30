use crate::support::{Player, User, after, as_agent, create, hub, load, run, state, titled};
use huxflux_tasks::{TaskState, finish_task, reopen_task};

#[tokio::test]
async fn a_reopened_task_is_as_new_and_others_wait_for_it_again() {
    let hub = hub();
    let first = create(&hub, titled("1")).await;
    let second = create(&hub, after("2", &[first])).await;
    let agent = as_agent(Player::on(&hub, first).await.agent);
    assert_eq!(run(&hub, move |tx| reopen_task(tx, User, first)).await, Err("wrong_state"));
    run(&hub, move |tx| finish_task(tx, User, first)).await.unwrap();
    assert_eq!(state(&hub, second).await, TaskState::Ready);
    assert_eq!(run(&hub, move |tx| reopen_task(tx, agent, first)).await, Err("not_your_task"));
    run(&hub, move |tx| reopen_task(tx, User, first)).await.unwrap();
    let task = load(&hub, first).await.task;
    assert_eq!((task.state, task.worker), (TaskState::Ready, None));
    assert_eq!(state(&hub, second).await, TaskState::Planned);
}

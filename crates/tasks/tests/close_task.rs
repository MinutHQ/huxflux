use crate::support::{Player, User, after, as_agent, create, hub, load, run, titled, titles};
use huxflux_tasks::{Attention, TaskState, close_task, finished_tasks};

#[tokio::test]
async fn a_closed_task_leaves_the_board_and_never_makes_others_ready() {
    let hub = hub();
    let first = create(&hub, titled("1")).await;
    let second = create(&hub, after("2", &[first])).await;
    let agent = as_agent(Player::on(&hub, first).await.agent);
    assert_eq!(run(&hub, move |tx| close_task(tx, agent, first)).await, Err("not_your_task"));
    run(&hub, move |tx| close_task(tx, User, first)).await.unwrap();
    assert_eq!(titles(&hub).await, ["2"]);
    let waiting = load(&hub, second).await.task;
    assert_eq!((waiting.state, waiting.needs_attention), (TaskState::Planned, Some(Attention::NeverReady)));
    assert_eq!(hub.events_about(&format!("task:{second}")).await, ["task.created", "task.changed"]);
    let old = hub.read(|connection| finished_tasks(connection, None, 10)).await;
    assert_eq!((old.len(), old[0].state, old[0].needs_attention), (1, TaskState::Closed, None));
    let older = hub.read(|connection| finished_tasks(connection, Some(1), 10)).await;
    assert_eq!(older.len(), 0);
}

use crate::support::{User, after, as_agent, create, hub, load, run, titled};
use huxflux_kernel::{AgentId, ChangeId, TaskId};
use huxflux_tasks::{TaskChange, TaskState, change_task, close_task, undo_change};
use huxflux_testkit::Hub;

async fn change(hub: &Hub, id: TaskId, change: TaskChange) -> ChangeId {
    run(hub, move |tx| change_task(tx, User, id, change)).await.unwrap();
    load(hub, id).await.changes.last().unwrap().id
}

#[tokio::test]
async fn one_change_is_undone_and_later_ones_stay() {
    let hub = hub();
    let id = create(&hub, titled("a")).await;
    let named = change(&hub, id, TaskChange { title: Some("b".into()), ..TaskChange::default() }).await;
    change(&hub, id, TaskChange { text: Some("x".into()), ..TaskChange::default() }).await;
    run(&hub, move |tx| undo_change(tx, User, named)).await.unwrap();
    let task = load(&hub, id).await;
    assert_eq!((task.task.title.as_str(), task.text.as_str()), ("a", "x"));
    assert_eq!(run(&hub, move |tx| undo_change(tx, User, named)).await, Err("changed_since"));
    let undoing = task.changes.last().unwrap().id;
    run(&hub, move |tx| undo_change(tx, User, undoing)).await.unwrap();
    assert_eq!(load(&hub, id).await.task.title, "b");
}

#[tokio::test]
async fn undoing_can_not_make_tasks_wait_for_each_other() {
    let hub = hub();
    let first = create(&hub, titled("1")).await;
    let second = create(&hub, after("2", &[first])).await;
    let freed =
        change(&hub, second, TaskChange { depends_on: Some([].into()), ..TaskChange::default() }).await;
    change(&hub, first, TaskChange { depends_on: Some([second].into()), ..TaskChange::default() }).await;
    assert_eq!(run(&hub, move |tx| undo_change(tx, User, freed)).await, Err("waits_for_itself"));
}

#[tokio::test]
async fn only_the_user_undoes_and_only_content() {
    let hub = hub();
    let id = create(&hub, titled("a")).await;
    run(&hub, move |tx| close_task(tx, User, id)).await.unwrap();
    let closed = load(&hub, id).await.changes.last().unwrap().id;
    assert_eq!(run(&hub, move |tx| undo_change(tx, User, closed)).await, Err("can_not_undo"));
    let agent = as_agent(AgentId::generate());
    assert_eq!(run(&hub, move |tx| undo_change(tx, agent, closed)).await, Err("user_only"));
    let missing = ChangeId::generate();
    assert_eq!(run(&hub, move |tx| undo_change(tx, User, missing)).await, Err("change_not_found"));
    assert_eq!(load(&hub, id).await.task.state, TaskState::Closed);
}

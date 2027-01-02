use crate::support::{
    Player, User, after, command, create, hub, join, load, repository, run, titled, workspace_of,
};
use huxflux_kernel::{ProjectId, TaskId};
use huxflux_tasks::{NewTask, TaskChange, TaskState, change_task, close_task};
use huxflux_tools::Role;

fn renamed(title: &str) -> TaskChange {
    TaskChange { title: Some(title.into()), ..TaskChange::default() }
}

fn needing(needs: &[TaskId]) -> TaskChange {
    TaskChange { depends_on: Some(needs.iter().copied().collect()), ..TaskChange::default() }
}

#[tokio::test]
async fn only_what_is_given_changes_and_it_is_remembered() {
    let hub = hub();
    let id = create(&hub, NewTask { text: "text".into(), ..titled("old") }).await;
    run(&hub, move |tx| change_task(tx, User, id, renamed("new"))).await.unwrap();
    run(&hub, move |tx| change_task(tx, User, id, renamed("new"))).await.unwrap();
    let task = load(&hub, id).await;
    assert_eq!((task.task.title.as_str(), task.text.as_str()), ("new", "text"));
    assert_eq!(task.changes.len(), 2, "nothing changed the second time");
    let edit = &task.changes[1];
    assert_eq!(
        (edit.by.as_str(), &edit.before["title"], &edit.after["title"]),
        ("user", &"old".into(), &"new".into())
    );
    assert!(edit.can_undo && edit.before.len() == 1);
    assert_eq!(hub.events_about(&format!("task:{id}")).await, ["task.created", "task.changed"]);
}

#[tokio::test]
async fn tasks_never_wait_for_each_other() {
    let hub = hub();
    let first = create(&hub, titled("1")).await;
    let second = create(&hub, after("2", &[first])).await;
    let third = create(&hub, after("3", &[second])).await;
    for needs in [first, second, third] {
        let circle = run(&hub, move |tx| change_task(tx, User, first, needing(&[needs]))).await;
        assert_eq!(circle, Err("waits_for_itself"), "{needs}");
    }
    run(&hub, move |tx| change_task(tx, User, third, needing(&[first]))).await.unwrap();
    run(&hub, move |tx| change_task(tx, User, second, needing(&[third]))).await.unwrap();
    assert_eq!(load(&hub, second).await.task.waits_for, [third].into());
}

#[tokio::test]
async fn a_worker_is_told_about_new_text_but_keeps_its_place() {
    let hub = hub();
    let id = create(&hub, titled("old")).await;
    let mut player = Player::on(&hub, id).await;
    let gates = TaskChange { gates: Some(vec![command("a")]), ..TaskChange::default() };
    run(&hub, move |tx| change_task(tx, User, id, gates)).await.unwrap();
    assert!(player.is_left_alone().await, "gates are no news for the worker");
    run(&hub, move |tx| change_task(tx, User, id, renamed("new"))).await.unwrap();
    assert!(player.hear().await.starts_with("Your task was changed. It is now:\n\nnew"));
}

#[tokio::test]
async fn a_worker_in_the_wrong_repository_can_be_moved_until_the_task_is_over() {
    let hub = hub();
    let place = TaskChange { repository: Some(repository(&hub).await), ..TaskChange::default() };
    let id = create(&hub, titled("a")).await;
    let mut player = Player::on(&hub, id).await;
    let old = workspace_of(&hub, player.agent).await;
    player.runner.pending().await;
    let again = place.clone();
    run(&hub, move |tx| change_task(tx, User, id, again)).await.unwrap();
    assert_ne!(workspace_of(&hub, player.agent).await, old);
    assert_eq!(load(&hub, id).await.task.repository, place.repository);

    let id = create(&hub, titled("b")).await;
    run(&hub, move |tx| close_task(tx, User, id)).await.unwrap();
    assert_eq!(run(&hub, move |tx| change_task(tx, User, id, place)).await, Err("already_started"));
}

#[tokio::test]
async fn only_a_leader_or_the_user_changes_tasks() {
    let hub = hub();
    let project = ProjectId::generate();
    let ours = create(&hub, NewTask { project: Some(project), ..titled("ours") }).await;
    let theirs = create(&hub, titled("theirs")).await;
    let player = Player::on(&hub, ours).await;
    let worker = join(&hub, player.agent, Role::WorkerWithTask, project).await;
    assert_eq!(run(&hub, move |tx| change_task(tx, worker, ours, renamed("x"))).await, Err("not_your_task"));
    let leader = join(&hub, player.agent, Role::Leader, project).await;
    run(&hub, move |tx| change_task(tx, leader, ours, renamed("better"))).await.unwrap();
    assert_eq!(load(&hub, ours).await.task.title, "better");
    assert_eq!(load(&hub, ours).await.task.state, TaskState::Working);
    let gates = TaskChange { gates: Some(vec![]), ..TaskChange::default() };
    assert_eq!(run(&hub, move |tx| change_task(tx, leader, ours, gates)).await, Err("user_only"));
    assert_eq!(
        run(&hub, move |tx| change_task(tx, leader, theirs, renamed("x"))).await,
        Err("task_not_found")
    );
}

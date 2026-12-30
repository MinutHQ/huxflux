//! A task and its issue move together, whoever moves first.

use std::collections::BTreeMap;

use crate::support::{Fault, MINUTE, User, World};
use huxflux_kernel::TaskId;
use huxflux_tasks::{Attention, Progress, TaskState, close_task, finish_task, go_on_with_task, reopen_task};
use huxflux_trackers::{Sends, TrackerChange, TrackerErrorKind, change_tracker};

async fn state(world: &World, id: TaskId) -> TaskState {
    world.task(id).await.task.state
}

#[tokio::test]
async fn the_issue_follows_the_task_with_one_request_each_time() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    let moves = async |expected: Progress| {
        world.settle().await;
        assert_eq!(world.own.asked(), [format!("move id-1 {expected:?}")]);
        assert_eq!(world.task(id).await.task.issue.unwrap().progress, Some(expected));
    };
    world.start(id).await;
    moves(Progress::Started).await;
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    moves(Progress::Done).await;
    world.run(move |tx| reopen_task(tx, User, id)).await.unwrap();
    moves(Progress::Open).await;
    world.run(move |tx| close_task(tx, User, id)).await.unwrap();
    moves(Progress::Closed).await;
    world.pass(30 * MINUTE).await;
    assert!(!world.own.asked().iter().any(|asked| asked.starts_with("move")));
}

#[tokio::test]
async fn the_task_follows_the_issue_while_nobody_works_on_it() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    for (to, expected) in [
        (Progress::Started, TaskState::Ready),
        (Progress::Done, TaskState::Done),
        (Progress::Started, TaskState::Ready),
        (Progress::Closed, TaskState::Closed),
        (Progress::Open, TaskState::Ready),
    ] {
        world.own.move_to("id-1", to);
        world.pass(2 * MINUTE).await;
        assert_eq!(state(&world, id).await, expected, "{to:?}");
        assert_eq!(world.own.progress("id-1"), to, "it isn't moved back");
    }
    assert!(!world.own.asked().iter().any(|asked| asked.starts_with("move")));
}

#[tokio::test]
async fn a_worker_is_never_stopped_and_the_user_decides() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.start(id).await;
    world.settle().await;
    let attention = async || world.task(id).await.task.needs_attention;
    assert_eq!(attention().await, None);
    world.own.move_to("id-1", Progress::Closed);
    world.pass(2 * MINUTE).await;
    assert_eq!(
        (state(&world, id).await, attention().await),
        (TaskState::Working, Some(Attention::IssueOver))
    );

    world.run(move |tx| go_on_with_task(tx, User, id)).await.unwrap();
    world.pass(5 * MINUTE).await;
    assert_eq!(attention().await, None);
    assert_eq!(world.run(move |tx| go_on_with_task(tx, User, id)).await, Err("issue_not_over"));
    // The hub knows of real work.
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.settle().await;
    assert_eq!(world.own.progress("id-1"), Progress::Done);
}

#[tokio::test]
async fn an_issue_that_is_gone_stops_nobody_and_can_come_back() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.start(id).await;
    world.settle().await;
    let issue = world.own.remove("id-1");
    world.pass(2 * MINUTE).await;
    let task = world.task(id).await.task;
    assert_eq!((task.state, task.needs_attention), (TaskState::Working, Some(Attention::IssueOver)));
    assert!(task.issue.unwrap().is_gone);
    world.own.asked();
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.settle().await;
    assert_eq!(world.own.asked(), [""; 0]);
    world.own.put(issue);
    world.pass(2 * MINUTE).await;
    assert!(!world.task(id).await.task.issue.unwrap().is_gone);
    assert_eq!(world.own.progress("id-1"), Progress::Done);
}

#[tokio::test]
async fn an_old_answer_does_not_undo_a_move() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.settle().await;
    world.own.fail(&[Fault::Old]);
    world.pass(MINUTE).await;
    assert_eq!((state(&world, id).await, world.own.progress("id-1")), (TaskState::Done, Progress::Done));
    // Someone opens it again.
    world.own.move_to("id-1", Progress::Open);
    world.pass(5 * MINUTE).await;
    assert_eq!(state(&world, id).await, TaskState::Ready);
}

#[tokio::test]
async fn a_move_whose_answer_was_lost_is_not_a_problem() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.own.fail(&[Fault::Lost]);
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.pass(5 * MINUTE).await;
    assert_eq!((state(&world, id).await, world.own.progress("id-1")), (TaskState::Done, Progress::Done));
    assert_eq!(world.task(id).await.task.issue.unwrap().problem, None);
}

#[tokio::test]
async fn a_move_that_is_refused_is_shown_and_tried_less_and_less() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    world.own.fail(&[Fault::Error(TrackerErrorKind::Refused)]);
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.pass(2 * MINUTE).await;
    let issue = world.task(id).await.task.issue.unwrap();
    assert_eq!(issue.problem.as_deref(), Some("No."), "reading it doesn't hide the problem");
    assert_eq!((state(&world, id).await, world.connection().await.problem), (TaskState::Done, None));
    let moves = world.own.asked().iter().filter(|asked| asked.starts_with("move")).count();
    assert_eq!(moves, 1);
    world.pass(4 * MINUTE).await;
    assert_eq!(world.own.progress("id-1"), Progress::Done);
    assert_eq!(world.task(id).await.task.issue.unwrap().problem, None);
}

#[tokio::test]
async fn the_users_own_states_are_used_both_ways() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    let states = Some(BTreeMap::from([(Progress::Done, "In review".to_owned())]));
    let (tracker, change) = (world.id, TrackerChange { states, ..TrackerChange::default() });
    world.run(move |tx| change_tracker(tx, User, tracker, change)).await.unwrap();
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.pass(10 * MINUTE).await;
    let task = world.task(id).await.task;
    assert_eq!((task.state, task.issue.unwrap().state.as_deref()), (TaskState::Done, Some("In review")));
    // A person looked at it and closes it for good.
    world.own.move_to("id-1", Progress::Done);
    world.pass(10 * MINUTE).await;
    assert_eq!(state(&world, id).await, TaskState::Done);
}

#[tokio::test]
async fn without_permission_no_issue_moves() {
    let world = World::with(Vec::new(), Sends { state: false, ..Sends::default() }).await;
    let id = world.linked("WEB-1").await;
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.pass(10 * MINUTE).await;
    assert_eq!((state(&world, id).await, world.own.progress("id-1")), (TaskState::Done, Progress::Open));
}

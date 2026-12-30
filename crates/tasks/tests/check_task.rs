use crate::support::{
    Player, User, after, as_agent, command, create, gates_done, hub, load, run, state, titled, unfit,
    workspace_of,
};
use huxflux_kernel::WorkspaceId;
use huxflux_protocol::Unfit;
use huxflux_tasks::{
    Attention, CheckState, Gate, NewTask, TaskChange, TaskState, Unblocker, block_task, change_task,
    check_task, close_task, continue_task, passed_gates,
};
use huxflux_testkit::Hub;
use huxflux_workspaces::remove_workspace;

fn tested() -> NewTask {
    NewTask { gates: vec![command("lint"), command("tests")], ..titled("Do it") }
}

async fn passed(hub: &Hub, workspace: WorkspaceId, revision: &'static str) -> Vec<String> {
    hub.read(move |connection| passed_gates(connection, workspace, revision)).await
}

#[tokio::test]
async fn a_task_is_done_when_its_gates_have_passed_and_then_others_are_ready() {
    let hub = hub();
    let id = create(&hub, tested()).await;
    let next = create(&hub, after("next", &[id])).await;
    let mut player = Player::on(&hub, id).await;
    let (command, run) = player.finish(&hub, id).await;
    assert_eq!(run.gates.iter().map(|gate| gate.name.as_str()).collect::<Vec<_>>(), ["lint", "tests"]);
    let task = load(&hub, id).await.task;
    assert_eq!((task.state, task.check.unwrap().state), (TaskState::Checking, CheckState::Running));
    assert_eq!(task.needs_attention, None);

    player.runner.done(command, &gates_done(&run, "r1", 0)).await;
    let task = load(&hub, id).await.task;
    let check = task.check.unwrap();
    assert_eq!(
        (task.state, check.state, check.revision.as_deref()),
        (TaskState::Done, CheckState::Passed, Some("r1"))
    );
    assert_eq!(state(&hub, next).await, TaskState::Ready);
    assert_eq!(hub.events_about(&format!("task:{next}")).await, ["task.created", "task.changed"]);
    assert_eq!(load(&hub, id).await.changes.last().unwrap().by, "hub");
    assert!(player.is_left_alone().await, "good news costs no turn");

    let workspace = workspace_of(&hub, player.agent).await;
    assert_eq!(passed(&hub, workspace, "r1").await, ["lint", "tests"]);
    assert!(passed(&hub, workspace, "r2").await.is_empty(), "other work");
    assert!(passed(&hub, WorkspaceId::generate(), "r1").await.is_empty(), "another place");
}

#[tokio::test]
async fn a_failed_gate_sends_the_task_back_with_the_reason() {
    let hub = hub();
    let id = create(&hub, tested()).await;
    let mut player = Player::on(&hub, id).await;
    player.check(&hub, id, "r1", 2).await;
    let told = player.hear().await;
    assert!(told.starts_with("The check \"lint\" ended with 2:\nthe output"), "{told}");
    assert_eq!(state(&hub, id).await, TaskState::Working);
    player.check(&hub, id, "r2", 0).await;
    let task = load(&hub, id).await.task;
    assert_eq!((task.state, task.check.unwrap().round), (TaskState::Done, 2));
}

#[tokio::test]
async fn only_saved_work_that_stays_the_same_can_pass() {
    let hub = hub();
    let id = create(&hub, tested()).await;
    let mut player = Player::on(&hub, id).await;
    let workspace = workspace_of(&hub, player.agent).await;
    for (why, said) in [(Unfit::Unsaved, "isn't saved"), (Unfit::Changed, "Files changed")] {
        let (command, run) = player.finish(&hub, id).await;
        player.runner.done(command, &unfit(why, gates_done(&run, "r1", 0))).await;
        assert!(player.hear().await.contains(said));
        assert_eq!(state(&hub, id).await, TaskState::Working);
        assert!(passed(&hub, workspace, "r1").await.is_empty(), "{why:?}");
    }
}

#[tokio::test]
async fn a_late_or_repeated_result_changes_nothing() {
    let hub = hub();
    let id = create(&hub, tested()).await;
    let mut player = Player::on(&hub, id).await;
    let (command, gates) = player.finish(&hub, id).await;
    run(&hub, move |tx| close_task(tx, User, id)).await.unwrap();
    assert_eq!(load(&hub, id).await.task.check.unwrap().state, CheckState::Stopped);
    player.runner.done(command, &gates_done(&gates, "r1", 0)).await;
    player.runner.done(command, &gates_done(&gates, "r1", 1)).await;
    let task = load(&hub, id).await.task;
    assert_eq!((task.state, task.check.unwrap().state), (TaskState::Closed, CheckState::Stopped));
    assert!(player.is_left_alone().await);
}

#[tokio::test]
async fn new_gates_apply_from_the_next_check() {
    let hub = hub();
    let id = create(&hub, NewTask { gates: vec![command("a")], ..titled("x") }).await;
    let mut player = Player::on(&hub, id).await;
    let (command_id, gates) = player.finish(&hub, id).await;
    let stricter = TaskChange { gates: Some(vec![command("b"), Gate::Review]), ..TaskChange::default() };
    run(&hub, move |tx| change_task(tx, User, id, stricter)).await.unwrap();
    player.runner.done(command_id, &gates_done(&gates, "r1", 0)).await;
    assert_eq!(state(&hub, id).await, TaskState::Done);
}

#[tokio::test]
async fn trouble_that_the_worker_can_not_solve_goes_to_the_user() {
    let hub = hub();
    let id = create(&hub, tested()).await;
    let mut player = Player::on(&hub, id).await;
    let (command, _) = player.finish(&hub, id).await;
    player.runner.fail(command, "broken").await;
    let task = load(&hub, id).await.task;
    let blocked = task.blocked.unwrap();
    assert_eq!((task.state, task.needs_attention), (TaskState::Blocked, Some(Attention::Blocked)));
    assert_eq!((blocked.waits_for, blocked.by.as_str()), (Unblocker::User, "hub"));
    assert_eq!(blocked.reason, "The checks could not run. It did not work.");

    run(&hub, move |tx| continue_task(tx, User, id, None)).await.unwrap();
    player.hear().await;
    // The one that could not run counts as well.
    for round in 2..=5 {
        player.check(&hub, id, "r1", 1).await;
        if round < 5 {
            player.hear().await;
        }
    }
    let task = load(&hub, id).await.task;
    assert_eq!(task.state, TaskState::Blocked, "no worker tries forever");
    assert!(task.blocked.unwrap().reason.starts_with("The checks keep failing."));
}

#[tokio::test]
async fn only_the_worker_of_a_task_reports_it_finished() {
    let hub = hub();
    let (id, other) = (create(&hub, tested()).await, create(&hub, tested()).await);
    let player = Player::on(&hub, id).await;
    let caller = as_agent(player.agent);
    assert_eq!(run(&hub, move |tx| check_task(tx, caller, other)).await, Err("task_not_found"));
    assert_eq!(run(&hub, move |tx| check_task(tx, User, other)).await, Err("wrong_state"));
    run(&hub, move |tx| check_task(tx, User, id)).await.unwrap();
    assert_eq!(run(&hub, move |tx| check_task(tx, caller, id)).await, Err("wrong_state"), "once is enough");
}

#[tokio::test]
async fn an_old_result_does_not_count_for_a_new_check() {
    let hub = hub();
    let id = create(&hub, tested()).await;
    let mut player = Player::on(&hub, id).await;
    let (old, gates) = player.finish(&hub, id).await;
    run(&hub, move |tx| block_task(tx, User, id, "wait")).await.unwrap();
    run(&hub, move |tx| continue_task(tx, User, id, None)).await.unwrap();
    player.hear().await;
    let (new, _) = player.finish(&hub, id).await;
    player.runner.done(old, &gates_done(&gates, "r1", 0)).await;
    assert_eq!(state(&hub, id).await, TaskState::Checking);

    let machine = hub.pair().await;
    let mut stranger = hub.connect(machine).await;
    stranger.done(new, &gates_done(&gates, "r1", 0)).await;
    assert_eq!(state(&hub, id).await, TaskState::Checking, "another machine can't answer");
    player.runner.done(new, &gates_done(&gates, "r1", 0)).await;
    assert_eq!(state(&hub, id).await, TaskState::Done);
}

#[tokio::test]
async fn a_result_for_a_worker_that_is_gone_is_kept() {
    let hub = hub();
    let id = create(&hub, tested()).await;
    let mut player = Player::on(&hub, id).await;
    let (command, gates) = player.finish(&hub, id).await;
    let workspace = workspace_of(&hub, player.agent).await;
    run(&hub, move |tx| remove_workspace(tx, User, workspace, true)).await.unwrap();
    player.runner.done(command, &gates_done(&gates, "r1", 1)).await;
    let task = load(&hub, id).await.task;
    assert_eq!((task.state, task.needs_attention), (TaskState::Working, Some(Attention::WorkerGone)));
}

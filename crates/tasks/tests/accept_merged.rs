use huxflux_kernel::AgentId;
use huxflux_tasks::{CheckState, Gate, NewTask, TaskState, accept_merged};
use huxflux_testkit::Hub;

use crate::support::{Player, command, create, hub, load, run, state, titled, workspace_of};

async fn merge(hub: &Hub, worker: AgentId, commits: &[&str]) {
    let commits: Vec<String> = commits.iter().map(|&commit| commit.into()).collect();
    run(hub, move |tx| accept_merged(tx, worker, &commits)).await.unwrap();
}

#[tokio::test]
async fn merging_the_work_is_the_users_review() {
    let hub = hub();
    let id = create(&hub, titled("x")).await;
    let mut player = Player::on(&hub, id).await;
    player.check(&hub, id, "r1", 0).await;
    merge(&hub, player.agent, &["r0"]).await;
    assert_eq!(state(&hub, id).await, TaskState::Checking, "other work was merged");
    merge(&hub, player.agent, &["r0", "r1"]).await;
    let task = load(&hub, id).await.task;
    assert_eq!((task.state, task.needs_attention), (TaskState::Done, None));
    let workspace = workspace_of(&hub, player.agent).await;
    let gates = hub.read(move |connection| huxflux_tasks::passed_gates(connection, workspace, "r1")).await;
    assert_eq!(gates, ["review"]);
    merge(&hub, player.agent, &["r1"]).await;
}

/// The user can merge before the gates are done, or in the middle of the work.
#[tokio::test]
async fn it_never_stands_in_for_other_gates() {
    let hub = hub();
    let gates = vec![Gate::Review, command("tests")];
    let id = create(&hub, NewTask { gates, ..titled("x") }).await;
    let mut player = Player::on(&hub, id).await;
    merge(&hub, player.agent, &["r1"]).await;
    assert_eq!(state(&hub, id).await, TaskState::Working);
    player.finish(&hub, id).await;
    merge(&hub, player.agent, &["r1"]).await;
    let task = load(&hub, id).await.task;
    assert_eq!((task.state, task.check.unwrap().state), (TaskState::Checking, CheckState::Running));
}

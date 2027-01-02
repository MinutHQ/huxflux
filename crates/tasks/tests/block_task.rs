use crate::support::{Player, User, create, hub, join, load, run, titled};
use huxflux_kernel::ProjectId;
use huxflux_tasks::{Attention, NewTask, TaskState, Unblocker, block_task, continue_task};
use huxflux_tools::Role;

#[tokio::test]
async fn a_block_says_why_and_who_can_solve_it() {
    let hub = hub();
    let project = ProjectId::generate();
    for (project, role, expected) in [
        (None, Role::WorkerWithTask, Unblocker::User),
        (Some(project), Role::WorkerWithTask, Unblocker::Leader),
        (Some(project), Role::Leader, Unblocker::User),
    ] {
        let id = create(&hub, NewTask { project, ..titled("x") }).await;
        let player = Player::on(&hub, id).await;
        let caller = match project {
            Some(project) => join(&hub, player.agent, role, project).await,
            None => crate::support::as_agent(player.agent),
        };
        assert_eq!(run(&hub, move |tx| block_task(tx, caller, id, " ")).await, Err("invalid_text"));
        run(&hub, move |tx| block_task(tx, caller, id, "Which color?")).await.unwrap();
        let task = load(&hub, id).await.task;
        let blocked = task.blocked.unwrap();
        assert_eq!((task.state, blocked.reason.as_str()), (TaskState::Blocked, "Which color?"));
        assert_eq!((blocked.waits_for, blocked.by), (expected, player.agent.to_string()));
        let attention = (expected == Unblocker::User).then_some(Attention::Blocked);
        assert_eq!(task.needs_attention, attention, "{role:?}");
        run(&hub, move |tx| continue_task(tx, User, id, None)).await.unwrap();
        assert_eq!(load(&hub, id).await.task.blocked, None);
    }
}

#[tokio::test]
async fn only_work_that_has_begun_can_be_blocked() {
    let hub = hub();
    let id = create(&hub, titled("x")).await;
    assert_eq!(run(&hub, move |tx| block_task(tx, User, id, "why")).await, Err("wrong_state"));
}

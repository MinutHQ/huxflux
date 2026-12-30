use crate::support::{Player, User, as_agent, create, hub, join, run, state, titled};
use huxflux_kernel::ProjectId;
use huxflux_tasks::{NewTask, TaskState, finish_task};
use huxflux_tools::Role;

#[tokio::test]
async fn only_the_user_can_say_that_it_is_done() {
    let hub = hub();
    let project = ProjectId::generate();
    let id = create(&hub, NewTask { project: Some(project), ..titled("x") }).await;
    let agent = Player::on(&hub, id).await.agent;
    let leader = join(&hub, agent, Role::Leader, project).await;
    for caller in [as_agent(agent), leader] {
        assert_eq!(run(&hub, move |tx| finish_task(tx, caller, id)).await, Err("user_only"));
    }
    run(&hub, move |tx| finish_task(tx, User, id)).await.unwrap();
    assert_eq!(state(&hub, id).await, TaskState::Done);
    assert_eq!(run(&hub, move |tx| finish_task(tx, User, id)).await, Err("wrong_state"));
}

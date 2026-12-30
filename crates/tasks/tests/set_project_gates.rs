use crate::support::{Player, User, command, create, hub, join, load, run, state, titled};
use huxflux_kernel::ProjectId;
use huxflux_tasks::{NewTask, TaskState, project_gates, set_project_gates};
use huxflux_tools::Role;

#[tokio::test]
async fn tasks_without_gates_have_those_of_their_project() {
    let hub = hub();
    let project = ProjectId::generate();
    let own = NewTask { project: Some(project), gates: vec![command("lint")], ..titled("Own") };
    let (own, none) =
        (create(&hub, own).await, create(&hub, NewTask { project: Some(project), ..titled("None") }).await);
    let gates = [command("tests")];
    run(&hub, move |tx| set_project_gates(tx, User, project, &gates)).await.unwrap();
    for (id, expected) in [(own, "lint"), (none, "tests")] {
        let mut player = Player::on(&hub, id).await;
        let (_, asked) = player.finish(&hub, id).await;
        let names: Vec<_> = asked.gates.into_iter().map(|gate| gate.name).collect();
        assert_eq!(names, [expected]);
    }
}

#[tokio::test]
async fn work_that_passes_them_is_done_without_the_user() {
    let hub = hub();
    let project = ProjectId::generate();
    let id = create(&hub, NewTask { project: Some(project), ..titled("1") }).await;
    let gates = [command("tests")];
    run(&hub, move |tx| set_project_gates(tx, User, project, &gates)).await.unwrap();
    let mut player = Player::on(&hub, id).await;
    player.check(&hub, id, "r1", 0).await;
    assert_eq!(state(&hub, id).await, TaskState::Done);
    assert!(load(&hub, id).await.task.gates.is_empty(), "it has none of its own");
}

#[tokio::test]
async fn only_the_user_chooses_them() {
    let hub = hub();
    let project = ProjectId::generate();
    let agent = Player::on(&hub, create(&hub, titled("1")).await).await.agent;
    let leader = join(&hub, agent, Role::Leader, project).await;
    let refused = run(&hub, move |tx| set_project_gates(tx, leader, project, &[command("a")])).await;
    assert_eq!(refused, Err("user_only"));
    let twice = [command("a"), command("a")];
    let refused = run(&hub, move |tx| set_project_gates(tx, User, project, &twice)).await;
    assert_eq!(refused, Err("invalid_gate"));
    assert_eq!(hub.read(move |connection| project_gates(connection, project)).await.len(), 0);
}

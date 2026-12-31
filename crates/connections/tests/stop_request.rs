use crate::support::{PROJECT, World, connect, rights, work};
use huxflux_connections::{Kind, NewRequest, State, stop_request};
use huxflux_kernel::OutsideRequestId;
use huxflux_projects::{ProjectState, project};
use huxflux_protocol::{Outcome, PREPARE_WORKSPACE, PrepareWorkspace, STOP_TURN, StopTurn};

async fn stop(world: &World, id: OutsideRequestId) -> Result<(), &'static str> {
    let me = world.me;
    world.run(move |tx| stop_request(tx, me, id)).await
}

#[tokio::test]
async fn stopping_ends_only_this_request() {
    let mut world = World::new().await;
    let (first, turn) = world.working("Go").await;
    let agent = world.load(first).await.request.agent;
    let more = NewRequest { kind: Kind::Message, to: Some(agent), ..work("More") };
    let second = world.ask(more).await.unwrap();
    stop(&world, second).await.unwrap();
    assert_eq!((world.state(first).await, world.state(second).await), (State::Working, State::Cancelled));
    assert!(world.runner.pending().await.is_empty(), "the first goes on");

    let (other, _) = connect(&world.hub, rights(world.machine)).await;
    let theirs = world.run(move |tx| stop_request(tx, other, first)).await;
    assert_eq!(theirs, Err("request_not_found"));
    stop(&world, first).await.unwrap();
    let (command, _) = world.runner.expect::<StopTurn>(STOP_TURN).await;
    world.runner.done(command, &()).await;
    world.end(turn, Outcome::Stopped).await;
    assert_eq!(world.state(first).await, State::Cancelled);
    stop(&world, first).await.unwrap();
}

#[tokio::test]
async fn stopping_a_project_closes_it_and_a_task_isnt_done() {
    let world = World::new().await;
    let id = world.ask(NewRequest { text: "Dark mode".into(), ..PROJECT }).await.unwrap();
    let known = world.load(id).await.request.project.unwrap();
    stop(&world, id).await.unwrap();
    let state = world.hub.read(move |connection| project(connection, known)).await.state;
    assert_eq!((state, world.state(id).await), (ProjectState::Closed, State::Cancelled));
    let id = world.ask(NewRequest { kind: Kind::Task, ..work("x") }).await.unwrap();
    stop(&world, id).await.unwrap();
    assert_eq!(world.state(id).await, State::Cancelled);
}

#[tokio::test]
async fn nothing_goes_on_once_the_key_is_taken_back() {
    let mut world = World::new().await;
    let (id, turn) = world.working("Go").await;
    let project = world.ask(NewRequest { text: "Dark mode".into(), ..PROJECT }).await.unwrap();
    world.take_back().await;
    world.catch_up().await;
    // The project's leader has asked for a folder before.
    world.runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(world.runner.expect::<StopTurn>(STOP_TURN).await.1.turn, turn);
    world.end(turn, Outcome::Stopped).await;
    assert_eq!((world.state(id).await, world.state(project).await), (State::Cancelled, State::Cancelled));
}

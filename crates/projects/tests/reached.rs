use crate::support::{Team, User, caller, merged, react, run, say};
use huxflux_projects::{Attention, ProjectChange, ProjectState, change_project, move_project};
use huxflux_protocol::{Failure, MERGE, Merge, Outcome};
use huxflux_store::Replay;
use huxflux_tasks::{TaskState, close_task, reopen_task};

async fn needs(team: &Team) -> Option<Attention> {
    react(&team.hub).await;
    team.load().await.needs_attention
}

/// One task is done and merged, and the leader has reported.
async fn reached() -> Team {
    let mut team = Team::new(Some(2)).await;
    team.finished("1", "r1").await;
    team.merge(merged()).await;
    team.hear(team.leader).await;
    assert_eq!(needs(&team).await, Some(Attention::GoalReached));
    team
}

#[tokio::test]
async fn the_user_looks_once_everything_is_merged_and_the_leader_has_reported() {
    let mut team = Team::new(Some(2)).await;
    assert_eq!(needs(&team).await, None, "there were no tasks yet");
    team.finished("1", "r1").await;
    assert_eq!(needs(&team).await, None, "it is still being merged");
    team.merge(merged()).await;
    assert_eq!(needs(&team).await, None, "the leader is about to hear it");
    let start = team.start(team.leader).await;
    assert_eq!(needs(&team).await, None, "it may plan more");
    team.planned("2").await;
    team.end(&start, Outcome::Finished).await;
    assert_eq!(needs(&team).await, None);

    let (agent, turn) = team.hire(2).await;
    team.end(&turn, Outcome::Finished).await;
    assert_eq!(needs(&team).await, None, "the worker stopped too early");
    team.hear(team.leader).await;
    assert_eq!(needs(&team).await, None);
    say(&team.hub, User, agent, "Go on").await;
    let turn = team.start(agent).await;
    let id = team.hub.read(move |connection| huxflux_tasks::task_of(connection, agent)).await.unwrap();
    team.check(id, &turn, "r2", true).await;
    team.merge(merged()).await;
    team.hear(team.leader).await;
    assert_eq!(needs(&team).await, Some(Attention::GoalReached));
    let since = team.load().await.reached_at_ms;
    assert!(since.is_some());
    assert_eq!((needs(&team).await, team.load().await.reached_at_ms), (Some(Attention::GoalReached), since));
}

#[tokio::test]
async fn new_work_takes_it_back_until_that_is_done_too() {
    let mut team = reached().await;
    let id = team.plan(User, "2").await;
    assert_eq!(needs(&team).await, None);
    team.hear(team.leader).await;
    assert_eq!(needs(&team).await, None);
    run(&team.hub, move |tx| close_task(tx, User, id)).await.unwrap();
    assert_eq!(needs(&team).await, Some(Attention::GoalReached), "nothing else is left");

    let (id, goal) = (team.id, Some("Also at night".into()));
    let change = ProjectChange { goal, ..ProjectChange::default() };
    run(&team.hub, move |tx| change_project(tx, User, id, &change)).await.unwrap();
    assert_eq!(needs(&team).await, None);
    team.hear(team.leader).await;
    assert_eq!(needs(&team).await, Some(Attention::GoalReached), "it says that nothing is missing");
}

#[tokio::test]
async fn who_talks_to_the_leader_has_seen_it() {
    let mut team = reached().await;
    say(&team.hub, User, team.leader, "Nice. How does it work?").await;
    assert_eq!(needs(&team).await, None);
    team.hear(team.leader).await;
    assert_eq!(needs(&team).await, None, "the user is told about the answer anyway");
    team.finished("2", "r2").await;
    team.merge(merged()).await;
    team.hear(team.leader).await;
    assert_eq!(needs(&team).await, Some(Attention::GoalReached));
}

#[tokio::test]
async fn only_the_user_closes_a_project_and_that_answers_it() {
    let team = reached().await;
    assert_eq!(team.load().await.state, ProjectState::Active);
    let id = team.id;
    for state in [ProjectState::Closed, ProjectState::Active] {
        run(&team.hub, move |tx| move_project(tx, User, id, state)).await.unwrap();
        assert_eq!(needs(&team).await, None, "{state:?}");
    }
}

#[tokio::test]
async fn without_a_result_there_is_nothing_to_look_at() {
    let mut team = Team::new(Some(1)).await;
    let id = team.planned("1").await;
    let leader = caller(&team.hub, team.leader).await;
    run(&team.hub, move |tx| close_task(tx, leader, id)).await.unwrap();
    assert_eq!(needs(&team).await, None, "nothing was done");

    team.finished("2", "r2").await;
    team.merge(merged()).await;
    let start = team.start(team.leader).await;
    let failure = Failure { code: "x".into(), message: "Out of memory.".into() };
    team.end(&start, Outcome::Failed(failure)).await;
    assert_eq!(needs(&team).await, None, "the leader hasn't reported");
}

#[tokio::test]
async fn work_that_could_not_be_merged_is_shown_with_it() {
    let mut team = Team::new(Some(1)).await;
    let (id, _) = team.finished("1", "r1").await;
    let (command, _) = team.runner.expect::<Merge>(MERGE).await;
    team.runner.fail(command, "disk_full").await;
    react(&team.hub).await;
    team.hear(team.leader).await;
    assert_eq!(team.state(id).await, TaskState::Done);
    assert_eq!(needs(&team).await, Some(Attention::GoalReached));
    assert_eq!(team.load().await.merges.len(), 1);

    run(&team.hub, move |tx| reopen_task(tx, User, id)).await.unwrap();
    react(&team.hub).await;
    team.hear(team.leader).await;
    let turn = team.hire(1).await.1;
    team.check(id, &turn, "r2", true).await;
    team.merge(merged()).await;
    team.hear(team.leader).await;
    assert_eq!(team.load().await.merges.len(), 0, "newer work was merged");
}

#[tokio::test]
async fn nobody_looks_at_a_result_while_someone_still_works() {
    let mut team = Team::new(Some(1)).await;
    let (_, worker) = team.finished("1", "r1").await;
    team.merge(merged()).await;
    let reporting = team.start(team.leader).await;
    say(&team.hub, User, worker, "What did you change?").await;
    let answering = team.start(worker).await;
    team.end(&reporting, Outcome::Finished).await;
    assert_eq!(needs(&team).await, None);
    team.end(&answering, Outcome::Finished).await;
    assert_eq!(needs(&team).await, Some(Attention::GoalReached));
}

#[tokio::test]
async fn work_that_is_done_but_not_merged_yet_is_no_result() {
    let mut team = reached().await;
    let id = team.planned("2").await;
    let (_, turn) = team.hire(2).await;
    let (command, done) = team.gates(id, &turn, "r2", true).await;
    assert_eq!(needs(&team).await, None);
    let before = team.hub.read(huxflux_store::current_seq).await;
    team.end_gates_late(command, &done).await;
    let Replay::Events(events) = team.hub.store.events_after(before, 100).await.unwrap() else {
        panic!("events are missing");
    };
    let shown: Vec<_> = events.iter().filter(|event| event.kind == "project.changed").collect();
    assert!(shown.is_empty(), "{shown:?}");
    team.merge(merged()).await;
    team.hear(team.leader).await;
    assert_eq!(needs(&team).await, Some(Attention::GoalReached));
}

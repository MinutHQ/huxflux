use crate::support::{Team, User, caller, conflicts, merged, react, run, worker};
use huxflux_agents::answer_approval;
use huxflux_kernel::{CommandId, TaskId};
use huxflux_policy::{Action, Answer, Attempted, Level, Scope, set_level, waiting_requests};
use huxflux_projects::{ProjectMergeState, ProjectState, Work, may_start, merge_into, move_project};
use huxflux_protocol::{GatesDone, MERGE, Merge, MergeDone, Outcome};
use huxflux_store::Tx;
use huxflux_tasks::{Assignee, NewTask, TaskState, assign_task, create_task, reopen_task};
use huxflux_workspaces::workspace;
use serde_json::json;

async fn level(team: &Team, action: Action, level: Level) {
    let scope = Scope::Project(team.id);
    run(&team.hub, move |tx| set_level(tx, User, scope, action, Some(level))).await.unwrap();
}

#[tokio::test]
async fn finished_tasks_are_merged_one_at_a_time_and_the_leader_hears_it_once() {
    let mut team = Team::new(Some(2)).await;
    level(&team, Action::MergeMain, Level::Never).await;
    let (one, two) = (team.planned("1").await, team.planned("2").await);
    let first = team.hire(1).await.1;
    let second = team.hire(2).await.1;
    team.check(one, &first, "r1", true).await;
    let (command, merge) = team.runner.expect::<Merge>(MERGE).await;
    let line = team.load().await.lines.remove(0).line;
    assert_eq!((merge.revision.as_deref(), &merge.into), (Some("r1"), &line), "exactly what was checked");
    team.check(two, &second, "r2", true).await;
    assert!(team.is_quiet().await, "the second waits for the first");
    team.runner.done(command, &merged()).await;
    react(&team.hub).await;

    let merge = team.merge(merged()).await;
    assert_eq!((merge.revision.as_deref(), &merge.into), (Some("r2"), &line));
    let text = |number| format!("\n- #{number} \"{number}\" is done and its work is merged into {line}.");
    let news = format!("News from the project:{}{}", text(1), text(2));
    assert_eq!(team.hear(team.leader).await, format!("{news}\n\nNothing else is planned or running."));
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn a_conflict_is_work_for_the_same_worker_and_not_for_the_leader() {
    let mut team = Team::new(Some(1)).await;
    let (id, agent) = team.finished("1", "r1").await;
    let line = team.merge(conflicts()).await.into;
    let start = team.start(agent).await;
    assert!(
        start.message.text.starts_with(&format!(
            "Your work can't be merged. It conflicts with {line} in: a.txt, b.txt. \
             Merge {line} into your own line first. It is already in your local repository, so there is \
             nothing to fetch."
        )),
        "{}",
        start.message.text
    );
    assert_eq!(team.state(id).await, TaskState::Working);
    assert!(team.is_quiet().await);
    team.check(id, &start, "r2", true).await;
    assert_eq!(team.merge(merged()).await.revision.as_deref(), Some("r2"));
    assert!(team.hear(team.leader).await.contains("is merged into"));
}

#[tokio::test]
async fn a_conflict_waits_until_the_project_has_room() {
    let mut team = Team::new(Some(1)).await;
    let (id, agent) = team.finished("1", "r1").await;
    let (merge, _) = team.runner.expect::<Merge>(MERGE).await;
    team.planned("2").await;
    let (_, busy) = team.hire(2).await;
    team.runner.done(merge, &conflicts()).await;
    assert!(team.is_quiet().await);
    assert_eq!(team.load().await.merges.remove(0).state, ProjectMergeState::Returning);
    run(&team.hub, |tx| {
        let second = huxflux_tasks::tasks(tx.connection(), &huxflux_tasks::Filter::default())?;
        let second = second.iter().find(|task| task.number == 2).unwrap().id;
        huxflux_tasks::close_task(tx, User, second)
    })
    .await
    .unwrap();
    team.end(&busy, Outcome::Stopped).await;
    // Its worker is asked to stop, which this test doesn't answer.
    team.runner.pending().await;
    react(&team.hub).await;
    assert_eq!(team.state(id).await, TaskState::Working);
    assert_eq!(team.load().await.busy_workers, [agent]);
}

/// The second task builds on the first, whose worker has reported it finished.
async fn builds_on_the_first() -> (Team, TaskId, CommandId, GatesDone) {
    let mut team = Team::new(Some(2)).await;
    let first = team.planned("1").await;
    let next = NewTask {
        title: "2".into(),
        project: Some(team.id),
        depends_on: [first].into(),
        ..NewTask::default()
    };
    let leader = caller(&team.hub, team.leader).await;
    let second = run(&team.hub, move |tx| create_task(tx, leader, next)).await.unwrap();
    let (_, start) = team.hire(1).await;
    let (command, done) = team.gates(first, &start, "r1", true).await;
    (team, second, command, done)
}

#[tokio::test]
async fn work_that_builds_on_other_work_starts_once_that_is_merged() {
    let (mut team, _, command, done) = builds_on_the_first().await;
    assert_eq!(team.call("start_worker", json!({ "task": 2 })).await, "task_not_ready");
    team.runner.done(command, &done).await;
    assert_eq!(team.call("start_worker", json!({ "task": 2 })).await, "not_merged_yet", "before a reaction");
    react(&team.hub).await;
    assert_eq!(team.call("start_worker", json!({ "task": 2 })).await, "not_merged_yet");
    team.merge(merged()).await;
    assert!(team.hear(team.leader).await.ends_with("Ready to start: #2."));
    team.hire(2).await;
}

#[tokio::test]
async fn the_user_and_ordinary_tools_wait_for_the_merge_too() {
    let (mut team, id, command, done) = builds_on_the_first().await;
    let own = team.workspace(team.leader).await;
    let place = team.hub.read(move |connection| workspace(connection, own)).await.unwrap();
    let scout = worker(&team.hub, team.machine, place.repository).await;
    team.prepare().await;
    let start = move |tx: &mut Tx<'_>| {
        assign_task(tx, User, id, Assignee::Agent { agent: scout }, may_start).map(drop)
    };
    team.runner.done(command, &done).await;
    assert_eq!(run(&team.hub, start).await, Err("not_merged_yet"), "before a reaction");
    let leader = caller(&team.hub, team.leader).await;
    let assign = move |tx: &mut Tx<'_>| {
        let tool =
            huxflux_tasks::tools(may_start).into_iter().find(|tool| tool.definition().name == "save_task");
        tool.unwrap().call(tx, leader, json!({ "task": 2, "assign": "new" })).map(drop)
    };
    assert_eq!(run(&team.hub, assign).await, Err("not_merged_yet"), "the other tool that starts workers");
    react(&team.hub).await;
    assert_eq!(run(&team.hub, start).await, Err("not_merged_yet"));
    team.merge(merged()).await;
    assert_eq!(run(&team.hub, start).await, Ok(()));
}

#[tokio::test]
async fn the_main_line_has_a_stricter_rule_than_the_projects_own() {
    let mut team = Team::new(Some(1)).await;
    level(&team, Action::MergeIntegration, Level::Always).await;
    level(&team, Action::MergeMain, Level::Ask).await;
    team.finished("1", "r1").await;
    team.merge(merged()).await;
    team.hear(team.leader).await;
    let asked = team.call("merge", json!({ "task": 1, "into": "main" })).await;
    assert!(asked.starts_with("WaitingForUser"), "{asked}");
    let again = team.call("merge", json!({ "task": 1 })).await;
    assert!(again.starts_with("It is merged into "), "{again}");
    let leader = caller(&team.hub, team.leader).await;
    let own = Work::Own { revision: "mine".into() };
    let started = run(&team.hub, move |tx| merge_into(tx, leader, own, None)).await.unwrap();
    assert!(matches!(started, Attempted::Done(_)));
    assert_eq!(team.merge(merged()).await.revision.as_deref(), Some("mine"));
    assert_eq!(team.call("merge", json!({ "task": 7 })).await, "task_not_found");
    assert_eq!(team.call("merge", json!({})).await, "task_or_revision");
}

#[tokio::test]
async fn a_merge_that_needs_permission_goes_on_with_the_answer() {
    let mut team = Team::new(Some(1)).await;
    level(&team, Action::MergeIntegration, Level::Ask).await;
    for (title, answer, merges) in [("1", Answer::Approve, true), ("2", Answer::Decline, false)] {
        team.finished(title, title).await;
        assert!(team.is_quiet().await, "it waits for the user");
        let request = team.hub.read(waiting_requests).await.remove(0).id;
        run(&team.hub, move |tx| answer_approval(tx, User, request, answer)).await.unwrap();
        react(&team.hub).await;
        if merges {
            let told = team.start(team.leader).await;
            assert_eq!(team.merge(merged()).await.revision.as_deref(), Some(title));
            team.end(&told, Outcome::Finished).await;
            assert!(team.hear(team.leader).await.contains("is merged into"));
        } else {
            team.hear(team.leader).await;
            assert!(team.hear(team.leader).await.contains("The user said no to it."));
        }
    }
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn a_merge_that_fails_is_news_and_can_be_tried_again() {
    let mut team = Team::new(Some(1)).await;
    team.finished("1", "r1").await;
    let (command, _) = team.runner.expect::<Merge>(MERGE).await;
    team.runner.fail(command, "line_open").await;
    react(&team.hub).await;
    assert!(team.hear(team.leader).await.starts_with("#1 \"1\" is done and its work is not merged into "));
    assert_eq!(team.load().await.merges.remove(0).state, ProjectMergeState::NotMerged);
    assert!(team.call("merge", json!({ "task": 1 })).await.starts_with("It is being merged into "));
    let done = MergeDone::Merged { work: "w".into(), revision: "m".into() };
    team.merge(done).await;
    assert_eq!(team.load().await.merges.len(), 0);
}

/// The first is being merged, and the second waits for it.
async fn two_finished(team: &mut Team) -> (CommandId, TaskId) {
    let (one, two) = (team.planned("1").await, team.planned("2").await);
    let first = team.hire(1).await.1;
    let second = team.hire(2).await.1;
    team.check(one, &first, "r1", true).await;
    let (merge, _) = team.runner.expect::<Merge>(MERGE).await;
    team.check(two, &second, "r2", true).await;
    (merge, two)
}

#[tokio::test]
async fn work_that_is_open_again_is_not_merged() {
    let mut team = Team::new(Some(2)).await;
    let (merge, second) = two_finished(&mut team).await;
    run(&team.hub, move |tx| reopen_task(tx, User, second)).await.unwrap();
    team.runner.done(merge, &merged()).await;
    react(&team.hub).await;
    let heard = team.hear(team.leader).await;
    assert!(heard.contains("The user opened #2 \"2\" again"), "{heard}");
    assert!(team.is_quiet().await);
    assert_eq!(team.load().await.merges.len(), 0);
}

#[tokio::test]
async fn a_closed_project_merges_the_rest_once_it_is_open_again() {
    let mut team = Team::new(Some(2)).await;
    let (merge, _) = two_finished(&mut team).await;
    let id = team.id;
    run(&team.hub, move |tx| move_project(tx, User, id, ProjectState::Closed)).await.unwrap();
    team.runner.done(merge, &merged()).await;
    assert!(team.is_quiet().await);
    run(&team.hub, move |tx| move_project(tx, User, id, ProjectState::Active)).await.unwrap();
    assert_eq!(team.merge(merged()).await.revision.as_deref(), Some("r2"));
}

#[tokio::test]
async fn a_merge_that_the_leader_asked_for_is_told_while_others_work() {
    let mut team = Team::new(Some(1)).await;
    team.planned("1").await;
    team.hire(1).await;
    let leader = caller(&team.hub, team.leader).await;
    let own = Work::Own { revision: "mine".into() };
    let started = run(&team.hub, move |tx| merge_into(tx, leader, own, None)).await.unwrap();
    assert!(matches!(started, Attempted::Done(_)));
    team.merge(merged()).await;
    assert!(team.hear(team.leader).await.contains("merged into"));
}

use crate::support::{Fault, User, World, connection, named};
use huxflux_kernel::{AgentId, RepositoryId};
use huxflux_policy::{Caller, Subject};
use huxflux_tasks::{NewTask, Progress, RepositoryChoice, TaskChange, TaskState, change_task, create_task};
use huxflux_trackers::{NewIssue, Sends, TrackerErrorKind, add_issue, connect_tracker};

#[tokio::test]
async fn a_task_is_there_at_once_and_filled_when_the_issue_was_read() {
    let world = World::new().await;
    world.own.say("id-2", "Ann", "Look here first.");
    let id = world.add(named("https://issues.example.com/WEB-2")).await.unwrap();
    let before = world.task(id).await.task;
    assert_eq!((before.title.as_str(), before.issue.unwrap().url), ("WEB-2", None));

    world.settle().await;
    assert_eq!(world.own.asked(), ["person", "issues WEB-2", "comments id-2"]);
    let after = world.task(id).await;
    assert_eq!((after.task.title.as_str(), after.text.as_str()), ("Issue 2", "It fails."));
    assert_eq!(after.task.repository_choice, Some(RepositoryChoice::Waiting));
    let issue = after.task.issue.unwrap();
    assert_eq!(issue.url.as_deref(), Some("https://issues.example.com/WEB-2"));
    assert_eq!((issue.state.as_deref(), issue.progress), (Some("Todo"), Some(Progress::Open)));
    assert_eq!((issue.priority.as_deref(), issue.labels), (Some("High"), vec!["agent".to_owned()]));
    assert!(issue.is_linked && issue.wrote_text && issue.problem.is_none());
    assert_eq!(world.comments(id).await, ["issue:Ann: Look here first."]);
}

#[tokio::test]
async fn an_issue_has_one_task() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    assert_eq!(world.add(named("web-1")).await, Ok(id));
    let other = world.run(|tx| create_task(tx, User, NewTask { title: "x".into(), ..NewTask::default() }));
    let other = other.await.unwrap();
    let to_other = |issue: &str| NewIssue { task: Some(other), ..named(issue) };
    assert_eq!(world.add(to_other("WEB-1")).await, Err("issue_has_task"));
    assert_eq!(world.add(to_other("WEB-2")).await, Ok(other));
    assert_eq!(world.add(to_other("WEB-3")).await, Err("task_has_issue"));

    // It was given another key, which only the tracker knows.
    world.own.change("id-1", |issue| issue.key = "API-9".into());
    let again = world.add(named("API-9")).await.unwrap();
    world.settle().await;
    let issue = world.task(again).await.task.issue.unwrap();
    assert!(!issue.is_linked && issue.problem.unwrap().contains("API-9"));
}

#[tokio::test]
async fn an_existing_task_keeps_its_words_and_repository() {
    let world = World::new().await;
    let new = NewTask { title: "Mine".into(), text: "My words".into(), ..NewTask::default() };
    let id = world.run(move |tx| create_task(tx, User, new)).await.unwrap();
    world.write(id, User, "From before").await;
    world.add(NewIssue { task: Some(id), ..named("WEB-1") }).await.unwrap();
    world.settle().await;
    let details = world.task(id).await;
    assert_eq!((details.task.title.as_str(), details.text.as_str()), ("Mine", "My words"));
    assert!(!details.task.issue.unwrap().wrote_text);
    assert_eq!(world.own.said(), [""; 0], "nothing from before is sent");
    let change = TaskChange { title: Some("Still mine".into()), ..TaskChange::default() };
    world.run(move |tx| change_task(tx, User, id, change)).await.unwrap();
}

#[tokio::test]
async fn the_text_of_an_issue_is_changed_in_the_tracker() {
    let world = World::new().await;
    let id = world.linked("WEB-1").await;
    let change = |text: &str| TaskChange { text: Some(text.into()), ..TaskChange::default() };
    let (mine, same) = (change("Mine"), change("It fails."));
    assert_eq!(world.run(move |tx| change_task(tx, User, id, mine)).await, Err("issue_decides"));
    world.run(move |tx| change_task(tx, User, id, same)).await.unwrap();
    world.own.change("id-1", |issue| (issue.title, issue.text) = ("x".repeat(300), "New".into()));
    world.pass(crate::support::MINUTE).await;
    let details = world.task(id).await;
    assert_eq!((details.task.title, details.text.as_str()), ("x".repeat(100), "New"));
}

#[tokio::test]
async fn one_that_does_not_exist_says_so_and_is_tried_again() {
    let world = World::new().await;
    let id = world.add(named("WEB-9")).await.unwrap();
    world.settle().await;
    let issue = world.task(id).await.task.issue.unwrap();
    assert!(issue.is_linked && !issue.is_gone && issue.problem.is_some());
    world.own.asked();
    world.pass(crate::support::MINUTE).await;
    assert_eq!(world.own.asked(), [""; 0]);
    world.own.add(9);
    world.pass(5 * crate::support::MINUTE).await;
    let task = world.task(id).await.task;
    assert_eq!((task.title.as_str(), task.issue.unwrap().problem), ("Issue 9", None));
}

#[tokio::test]
async fn a_task_can_not_start_before_its_issue_was_read() {
    let world = World::new().await;
    let repository = Some(RepositoryId::generate());
    let id = world.add(NewIssue { repository, ..named("WEB-1") }).await.unwrap();
    let machine = world.machine;
    let assign = move |tx: &mut huxflux_store::Tx<'_>| {
        let new = huxflux_tasks::NewWorker {
            harness: "claude".into(),
            machine,
            repository: None,
            base: None,
            settings: std::collections::BTreeMap::new(),
            access: None,
        };
        huxflux_tasks::assign_task(tx, User, id, huxflux_tasks::Assignee::New(new), |_, _| Ok(())).map(drop)
    };
    assert_eq!(world.run(assign).await, Err("issue_not_read"));
    assert_eq!(world.task(id).await.task.state, TaskState::Ready);
}

#[tokio::test]
async fn a_key_needs_a_tracker_that_is_clear() {
    let world = World::new().await;
    assert_eq!(world.add(named("https://other.example.com/WEB-1")).await, Err("unknown_issue"));
    assert_eq!(world.add(named("fix the login")).await, Err("unknown_issue"));
    let trackers = world.trackers.clone();
    let second = connection(Vec::new(), Sends::default());
    let second = world.run(move |tx| connect_tracker(tx, User, &trackers, second)).await.unwrap();
    assert_eq!(world.add(named("WEB-1")).await, Err("which_tracker"));
    world.add(NewIssue { tracker: Some(second), ..named("WEB-1") }).await.unwrap();
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let trackers = world.trackers.clone();
    let refused = world.run(move |tx| add_issue(tx, agent, &trackers, &named("WEB-1"))).await;
    assert_eq!(refused, Err("user_only"));
}

#[tokio::test]
async fn a_bad_one_does_not_hold_up_the_others() {
    let world = World::new().await;
    let good = world.linked("WEB-1").await;
    world.own.fail(&[Fault::Error(TrackerErrorKind::Refused)]);
    let bad = world.add(named("WEB-2")).await.unwrap();
    world.settle().await;
    assert_eq!(world.task(bad).await.task.issue.unwrap().problem.as_deref(), Some("No."));
    assert_eq!(world.connection().await.problem, None);
    world.own.change("id-1", |issue| issue.title = "New".into());
    world.pass(crate::support::MINUTE).await;
    assert_eq!(world.task(good).await.task.title, "New");
}

use std::collections::BTreeSet;

use crate::support::{
    User, after, as_agent, command, create, hub, join, load, repository, run, state, titled, titles,
};
use huxflux_access::{Rights, add_connection};
use huxflux_agents::{NewAgent, create_agent};
use huxflux_kernel::{ProjectId, RepositoryId, TaskId};
use huxflux_policy::{Attempted, Caller};
use huxflux_profiles::Access;
use huxflux_tasks::{
    Filter, NewTask, Review, TaskChange, TaskState, change_task, close_task, create_task, finish_task,
    review_task, tasks,
};
use huxflux_tools::Role;

#[tokio::test]
async fn a_new_task_goes_to_the_end_of_the_board_and_gets_the_next_number() {
    let hub = hub();
    let first = create(&hub, NewTask { text: "all of it".into(), ..titled(" one ") }).await;
    let second = create(&hub, after("two", &[first])).await;
    assert_eq!(titles(&hub).await, ["one", "two"]);
    let (one, two) = (load(&hub, first).await, load(&hub, second).await);
    assert_eq!((one.text.as_str(), one.task.number, two.task.number), ("all of it", 1, 2));
    assert_eq!((one.task.state, two.task.state), (TaskState::Ready, TaskState::Planned));
    assert_eq!((&two.task.waits_for, two.task.created_by.as_str()), (&[first].into(), "user"));
    assert!(one.task.worker.is_none() && one.task.needs_attention.is_none());
    assert_eq!((one.changes.len(), one.changes[0].can_undo), (1, false));
    assert_eq!(hub.events_about(&format!("task:{first}")).await, ["task.created"]);
}

#[tokio::test]
async fn an_agents_task_stays_in_its_own_place_and_starts_nobody() {
    let hub = hub();
    let (machine, place) = (hub.pair().await, repository(&hub).await);
    let new = NewAgent {
        account: None,
        name: Some("worker".into()),
        message: None,
        harness: "claude".into(),
        machine,
        repository: Some(place),
        base: None,
        project: None,
        direct: false,
        access: None,
        settings: std::collections::BTreeMap::default(),
    };
    let Ok(Attempted::Done(agent)) = run(&hub, move |tx| create_agent(tx, User, new)).await else { panic!() };
    let elsewhere = NewTask { project: Some(ProjectId::generate()), ..titled("found a bug") };
    let copy = elsewhere.clone();
    let alone = run(&hub, move |tx| create_task(tx, as_agent(agent), copy)).await.unwrap();
    let task = load(&hub, alone).await.task;
    assert_eq!((task.project, task.repository, task.worker), (None, Some(place), None));
    assert_eq!(task.created_by, agent.to_string());

    let project = ProjectId::generate();
    let member = join(&hub, agent, Role::Worker, project).await;
    let inside = run(&hub, move |tx| create_task(tx, member, elsewhere)).await.unwrap();
    assert_eq!(load(&hub, inside).await.task.project, Some(project));

    let other = NewTask { repository: Some(repository(&hub).await), ..titled("for another one") };
    let (wanted, copy) = (other.repository, other.clone());
    assert_eq!(run(&hub, move |tx| create_task(tx, member, copy)).await, Err("leaders_only"));
    let leader = join(&hub, agent, Role::Leader, project).await;
    let split = run(&hub, move |tx| create_task(tx, leader, other)).await.unwrap();
    assert_eq!(load(&hub, split).await.task.repository, wanted);

    let gated = NewTask { gates: vec![command("tests")], ..titled("x") };
    assert_eq!(run(&hub, move |tx| create_task(tx, member, gated)).await, Err("user_only"));
    let hidden = create(&hub, titled("secret")).await;
    let refused = run(&hub, move |tx| create_task(tx, member, after("x", &[hidden]))).await;
    assert_eq!(refused, Err("task_not_found"));
}

#[tokio::test]
async fn a_task_needs_a_title_and_real_dependencies() {
    let hub = hub();
    assert_eq!(run(&hub, |tx| create_task(tx, User, titled(" "))).await, Err("invalid_name"));
    let missing = after("x", &[TaskId::generate()]);
    assert_eq!(run(&hub, move |tx| create_task(tx, User, missing)).await, Err("task_not_found"));
    let twice = NewTask { gates: vec![command("a"), command("a")], ..titled("x") };
    assert_eq!(run(&hub, move |tx| create_task(tx, User, twice)).await, Err("invalid_gate"));
    assert_eq!(titles(&hub).await.len(), 0);
    let fine = create(&hub, titled("fine")).await;
    assert_eq!(state(&hub, fine).await, TaskState::Ready);
}

#[tokio::test]
async fn the_board_shows_only_what_is_asked_for() {
    let hub = hub();
    let (project, place) = (Some(ProjectId::generate()), Some(repository(&hub).await));
    create(&hub, NewTask { project, ..titled("in project") }).await;
    create(&hub, NewTask { repository: place, ..titled("in repository") }).await;
    for (filter, expected) in [
        (Filter { project, ..Filter::default() }, vec!["in project"]),
        (Filter { repository: place, ..Filter::default() }, vec!["in repository"]),
        (Filter { project, repository: place, ..Filter::default() }, vec![]),
        (Filter { needs_attention: true, ..Filter::default() }, vec![]),
        (Filter::default(), vec!["in project", "in repository"]),
    ] {
        let asked = filter.clone();
        let found = hub.read(move |connection| tasks(connection, &asked)).await;
        let found: Vec<_> = found.iter().map(|task| task.title.as_str()).collect();
        assert_eq!(found, expected, "{filter:?}");
    }
}

#[tokio::test]
async fn an_outside_agent_has_only_the_tasks_that_it_created() {
    let hub = hub();
    let (machine, here, there) = (hub.pair().await, repository(&hub).await, RepositoryId::generate());
    let rights = Rights {
        repositories: BTreeSet::from([here]),
        machines: BTreeSet::from([machine]),
        harnesses: BTreeSet::from(["claude".into()]),
        access: Access::default(),
        workers: 1,
        tokens: 1,
        projects: true,
        answers_permissions: true,
        callbacks: BTreeSet::new(),
    };
    let me =
        Caller::Outside(run(&hub, move |tx| add_connection(tx, User, "x", None, rights)).await.unwrap().0);
    let new = |place| NewTask { repository: Some(place), ..titled("a") };
    let far = run(&hub, move |tx| create_task(tx, me, new(there))).await;
    assert_eq!(far, Err("repository_not_allowed"));
    let gates = NewTask { gates: vec![command("x")], ..new(here) };
    assert_eq!(run(&hub, move |tx| create_task(tx, me, gates)).await, Err("user_only"));
    let own = run(&hub, move |tx| create_task(tx, me, new(here))).await.unwrap();
    assert_eq!(load(&hub, own).await.task.created_by, me.name());
    let move_away = TaskChange { repository: Some(there), ..TaskChange::default() };
    assert_eq!(run(&hub, move |tx| change_task(tx, me, own, move_away)).await, Err("repository_not_allowed"));

    let theirs = create(&hub, new(here)).await;
    assert_eq!(run(&hub, move |tx| close_task(tx, me, theirs)).await, Err("task_not_found"));
    let needs = NewTask { depends_on: [theirs].into(), ..new(here) };
    assert_eq!(run(&hub, move |tx| create_task(tx, me, needs)).await, Err("task_not_found"));
    let passed = run(&hub, move |tx| review_task(tx, me, own, &Review::approve())).await;
    assert_eq!(passed, Err("user_only"), "the review stays the user's");
    assert_eq!(run(&hub, move |tx| finish_task(tx, me, own)).await, Err("user_only"));
    assert_eq!(run(&hub, move |tx| close_task(tx, me, own)).await, Ok(()));
}

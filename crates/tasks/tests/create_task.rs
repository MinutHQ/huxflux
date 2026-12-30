use crate::support::{
    User, after, as_agent, command, create, hub, join, load, repository, run, state, titled, titles,
};
use huxflux_agents::{NewAgent, create_agent};
use huxflux_kernel::{ProjectId, TaskId};
use huxflux_policy::Attempted;
use huxflux_tasks::{Filter, NewTask, TaskState, create_task, tasks};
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

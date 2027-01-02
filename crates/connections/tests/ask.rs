use crate::support::{PROJECT, User, World, connect, rights, work};
use huxflux_access::Rights;
use huxflux_agents::{agent, transcript};
use huxflux_connections::{Kind, NewRequest, State, ask, progress};
use huxflux_kernel::{AgentId, OutsideRequestId};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{Failure, GatesDone, Outcome, RUN_GATES, RunGates};
use huxflux_tasks::{Review, check_task, review_task, task};

#[tokio::test]
async fn a_worker_does_the_work_and_its_last_words_are_the_result() {
    let mut world = World::new().await;
    let id = world.ask(work("Fix the export")).await.unwrap();
    let waiting = world.load(id).await;
    assert_eq!((waiting.state, waiting.told.needs_user), (State::Working, false));
    assert!(waiting.told.waits_for.is_some());

    world.prepare().await;
    let start = world.started().await;
    let said = format!("{start:?}");
    assert!(said.contains("Fix the export") && said.contains("a bot, not the user"), "{said}");
    assert_eq!(world.load(id).await.told.waits_for, None);
    world.finish(start.turn, "It works again.").await;
    let done = world.load(id).await;
    assert_eq!((done.state, done.result.as_deref()), (State::Completed, Some("It works again.")));

    let (worker, me) = (done.request.agent, world.me);
    let known = world.hub.read(move |connection| agent(connection, worker)).await;
    assert_eq!((known.name.as_str(), known.connection), ("helper", Some(me)));
    let first = world.hub.read(move |connection| transcript(connection, worker, None, 10)).await;
    let message = first.iter().find(|entry| entry.kind == "message").unwrap();
    assert_eq!(message.content["author"]["id"], serde_json::json!(me), "the history says who wrote it");
}

#[tokio::test]
async fn work_that_fails_says_why() {
    let mut world = World::new().await;
    let (id, turn) = world.working("Go").await;
    let failure = Failure { code: "x".into(), message: "The disk is full.".into() };
    world.end(turn, Outcome::Failed(failure)).await;
    let failed = world.load(id).await;
    assert_eq!((failed.state, failed.result.as_deref()), (State::Failed, Some("The disk is full.")));
}

#[tokio::test]
async fn the_same_key_does_nothing_twice() {
    let world = World::new().await;
    let me = world.me;
    let send = async |text: &'static str, key: &'static str| {
        world.run(move |tx| ask(tx, me, &work(text), Some(key))).await
    };
    let first = send("Go", "a").await.unwrap();
    assert_eq!(send("Go", "a").await, Ok(first));
    assert_eq!(send("Stop", "a").await, Err("key_reused"));
    assert_ne!(send("Go", "b").await.unwrap(), first);
    let (other, _) = connect(&world.hub, rights(world.machine)).await;
    let theirs = world.run(move |tx| ask(tx, other, &work("Stop"), Some("a"))).await.unwrap();
    assert_ne!(theirs, first, "keys of others don't count");
}

#[tokio::test]
async fn a_follow_up_reaches_only_an_agent_that_worked_for_it_before() {
    let mut world = World::new().await;
    let (first, turn) = world.working("Go").await;
    world.finish(turn, "Done").await;
    let agent = world.load(first).await.request.agent;
    let more = |to| NewRequest { kind: Kind::Message, to: Some(to), ..work("And now the import") };
    let second = world.ask(more(agent)).await.unwrap();
    assert_eq!(world.state(second).await, State::Working);
    let turn = world.started().await.turn;
    world.finish(turn, "Also done").await;
    assert_eq!(world.load(second).await.result.as_deref(), Some("Also done"));
    assert_eq!(world.load(first).await.result.as_deref(), Some("Done"));

    assert_eq!(world.ask(more(AgentId::generate())).await, Err("conversation_not_found"));
    let (other, _) = connect(&world.hub, rights(world.machine)).await;
    let theirs = world.run(move |tx| ask(tx, other, &more(agent), None)).await;
    assert_eq!(theirs, Err("conversation_not_found"));
    let read = world.hub.store.read(move |connection| progress(connection, other, first)).await;
    assert_eq!(read.unwrap_err().code(), "request_not_found");
    let unknown = OutsideRequestId::generate();
    let read = world.hub.store.read(move |connection| progress(connection, other, unknown)).await;
    assert_eq!(read.unwrap_err().code(), "request_not_found", "both look the same");
}

#[tokio::test]
async fn a_task_is_done_once_the_user_accepts_it() {
    let mut world = World::new().await;
    let id = world.ask(NewRequest { kind: Kind::Task, ..work("Add dark mode") }).await.unwrap();
    world.prepare().await;
    let turn = world.started().await.turn;
    let known = world.load(id).await.request.task.unwrap();
    let details = world.hub.read(move |connection| task(connection, known)).await;
    assert_eq!((details.task.title.as_str(), details.text.as_str()), ("helper", "Add dark mode"));
    let worker = Caller::Agent(Subject { agent: world.load(id).await.request.agent, project: None });
    world.run(move |tx| check_task(tx, worker, known)).await.unwrap();
    let (command, _) = world.runner.expect::<RunGates>(RUN_GATES).await;
    let revision = Some("abc123".into());
    world.runner.done(command, &GatesDone { revision, unfit: None, results: vec![] }).await;
    world.finish(turn, "Look at it").await;
    let waiting = world.load(id).await;
    assert_eq!((waiting.state, waiting.told.needs_user), (State::Working, true), "{waiting:?}");
    world.run(move |tx| review_task(tx, User, known, &Review::approve())).await.unwrap();
    assert_eq!(world.state(id).await, State::Completed);
}

#[tokio::test]
async fn a_project_needs_the_right_and_its_limits() {
    let world = World::new().await;
    let new = || NewRequest { text: "Dark mode\nEverywhere".into(), ..PROJECT };
    let id = world.ask(new()).await.unwrap();
    let known = world.load(id).await;
    assert_eq!((known.request.title.as_str(), known.state), ("Dark mode", State::Working));
    assert!(known.request.project.is_some());
    let more = NewRequest { tokens: Some(101), ..new() };
    assert_eq!(world.ask(more).await, Err("too_many_tokens"));
    world.allow(Rights { projects: false, ..rights(world.machine) }).await;
    assert_eq!(world.ask(new()).await, Err("projects_not_allowed"));
}

#[tokio::test]
async fn nothing_starts_without_rights_or_beyond_them() {
    let world = World::new().await;
    for (wrong, expected) in [
        (NewRequest { machine: Some("moon".into()), ..work("x") }, "not_allowed"),
        (NewRequest { harness: Some("codex".into()), ..work("x") }, "not_allowed"),
        (NewRequest { repository: Some("secrets".into()), ..work("x") }, "not_allowed"),
        (NewRequest { hops: 6, ..work("x") }, "too_many_hops"),
        (work(&"x".repeat(100_001)), "text_too_long"),
    ] {
        assert_eq!(world.ask(wrong).await, Err(expected));
    }
    for _ in 0..3 {
        world.ask(work("x")).await.unwrap();
    }
    assert_eq!(world.ask(work("x")).await, Err("workers_busy"));
    world.take_back().await;
    assert_eq!(world.ask(work("x")).await, Err("connection_removed"));
}

#[tokio::test]
async fn who_asked_hears_that_the_user_has_to_give_something() {
    let mut world = World::new().await;
    let id = world.ask(work("Deploy it")).await.unwrap();
    world.prepare().await;
    world.started().await;
    let worker = Caller::Agent(Subject { agent: world.load(id).await.request.agent, project: None });
    let wanted = serde_json::json!({ "what": "Token", "why": "To deploy", "hosts": ["a.dev"] });
    let asked =
        world.run(move |tx| huxflux_agents::tools().remove(0).call(tx, worker, wanted).map(drop)).await;
    assert_eq!(asked, Ok(()));
    let told = world.load(id).await.told;
    assert!(told.needs_user && !told.waits_for.unwrap().contains("Token"), "no details for others");
}

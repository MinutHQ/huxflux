use std::sync::Arc;

use crate::support::{User, World, one, said};
use huxflux_agents::{
    LimitChoice, agent, answer_limit, answer_question, create_agent, dismiss_failure, mark_read,
    send_message, stop_agent,
};
use huxflux_attention::Kind;
use huxflux_kernel::{AgentId, ProjectId};
use huxflux_plugins::{
    Approval, Manifest, PluginChange, PluginCopy, PluginId, add_plugin, approve_plugin, change_plugin,
};
use huxflux_policy::{Action, Attempted, Caller, Level, Scope, Subject, set_level};
use huxflux_protocol::{ANSWER, Failure, GatesDone, Outcome, RUN_GATES, RunGates};
use huxflux_pulls::{Queue, Step, link_pull};
use huxflux_tasks::{
    Assignee, NewTask, Review, assign_task, block_task, check_task, close_task, continue_task, create_task,
    review_task,
};
use huxflux_tools::{Role, set_role};
use huxflux_workspaces::remove_workspace;
use serde_json::{Value, json};

fn failed(message: &str) -> Outcome {
    Outcome::Failed(Failure { code: "x".into(), message: message.into() })
}

async fn task(world: &World, title: &str, worker: AgentId) -> huxflux_kernel::TaskId {
    let new = NewTask { title: title.into(), ..NewTask::default() };
    let id = world.run(move |tx| create_task(tx, User, new)).await;
    world
        .run(move |tx| assign_task(tx, User, id, Assignee::Agent { agent: worker }, |_, _| Ok(())).map(drop))
        .await;
    id
}

#[tokio::test]
async fn a_question_waits_until_it_is_answered() {
    let mut world = World::new().await;
    assert_eq!(world.needs().await, []);
    let ann = world.worker("ann").await;
    let turn = world.start(ann).await;
    let question = world.ask(turn, "Which one?").await;
    let needs = world.needs().await;
    assert_eq!(world.listed().await, one(Kind::Question, "ann", "Which one?"));
    assert_eq!((needs[0].agent, needs[0].task), (Some(ann), None));
    assert_eq!(needs[0].answer_at, Some(format!("/v1/questions/{question}/answer")));

    world.run(move |tx| answer_question(tx, User, question, json!({ "content": null }))).await;
    assert_eq!(world.needs().await, []);
}

#[tokio::test]
async fn an_approval_waits_until_its_agent_is_gone() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let new = huxflux_agents::NewAgent {
        name: Some("helper".into()),
        message: None,
        harness: "claude".into(),
        machine: world.machine,
        repository: None,
        base: None,
        direct: false,
        project: None,
        access: None,
        settings: std::collections::BTreeMap::new(),
    };
    let project = ProjectId::generate();
    let caller = Caller::Agent(Subject { agent: ann, project: Some(project) });
    let asked = world.run(move |tx| {
        set_role(tx, ann, Role::Leader, Some(project))?;
        set_level(tx, User, Scope::Default, Action::StartWorker, Some(Level::Ask))?;
        create_agent(tx, caller, new)
    });
    assert!(matches!(asked.await, Attempted::NotAllowed(_)));
    let needs = world.needs().await;
    assert_eq!((needs.len(), needs[0].kind, needs[0].title.as_str()), (1, Kind::Approval, "ann"));
    assert!(needs[0].text.contains("helper"), "{}", needs[0].text);

    let workspace = world.hub.read(move |connection| agent(connection, ann)).await.workspace;
    world.run(move |tx| remove_workspace(tx, User, workspace, true)).await;
    assert_eq!(world.needs().await, []);
}

#[tokio::test]
async fn a_failed_turn_waits_until_the_agent_gets_another_one() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let turn = world.start(ann).await;
    world.end(turn, failed("Out of memory")).await;
    assert_eq!(world.listed().await, one(Kind::Failed, "ann", "Out of memory"));
    let turn = world.start(ann).await;
    assert_eq!(world.needs().await, []);
    world.end(turn, Outcome::Finished).await;
    assert_eq!(world.needs().await, []);
    world.start(ann).await;
    world.run(move |tx| stop_agent(tx, User, ann)).await;
    assert_eq!(world.needs().await, [], "the user stopped it");
}

#[tokio::test]
async fn a_usage_limit_waits_until_the_user_has_chosen() {
    let mut world = World::new().await;
    let (project, ann) = (ProjectId::generate(), world.worker("ann").await);
    // Also for the worker of a leader, because it is the user's plan.
    world.run(move |tx| set_role(tx, ann, Role::Worker, Some(project))).await;
    let choose = |choice| move |tx: &mut huxflux_store::Tx<'_>| answer_limit(tx, User, ann, choice);
    let turn = world.start(ann).await;
    let limit = |resets_at_ms| Outcome::UsageLimit { message: "Used up".into(), resets_at_ms };
    world.end(turn, limit(Some(i64::MAX))).await;
    let text = "The usage limit of claude is reached. Wait until it resets, or use another coding agent.";
    assert_eq!(world.listed().await, one(Kind::UsageLimit, "ann", text));
    assert_eq!(world.needs().await[0].answer_at, Some(format!("/v1/agents/{ann}/usage-limit")));
    world.run(choose(LimitChoice::Wait)).await;
    assert_eq!(world.needs().await, [], "it goes on by itself");
    world.run(choose(LimitChoice::TryNow)).await;
    let turn = world.started().await;
    world.end(turn, limit(None)).await;
    assert!(world.needs().await[0].text.contains("It isn't known when it resets."));
    world.run(move |tx| set_role(tx, ann, Role::Worker, None)).await;
    world.run(move |tx| stop_agent(tx, User, ann)).await;
    assert_eq!(world.needs().await, [], "the user gave it up");
}

#[tokio::test]
async fn in_a_project_the_leader_takes_care_of_failed_workers() {
    let mut world = World::new().await;
    let (project, ann) = (ProjectId::generate(), world.worker("ann").await);
    world.run(move |tx| set_role(tx, ann, Role::Worker, Some(project))).await;
    let turn = world.start(ann).await;
    world.end(turn, failed("no")).await;
    assert_eq!(world.needs().await, []);
    world.run(move |tx| set_role(tx, ann, Role::Leader, Some(project))).await;
    let needs = world.needs().await;
    assert_eq!((needs[0].kind, needs[0].project), (Kind::Failed, Some(project)));
}

#[tokio::test]
async fn what_the_worker_of_a_task_asks_is_listed_once() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let id = task(&world, "Paint", ann).await;
    let turn = world.started().await;
    world.ask(turn, "Which color?").await;
    assert_eq!(world.listed().await, one(Kind::Question, "ann", "Which color?"));
    assert_eq!(world.needs().await[0].task, Some(id));

    world.end(turn, failed("Out of paint")).await;
    assert_eq!(world.listed().await, one(Kind::Failed, "ann", "Out of paint"));
    let turn = world.start(ann).await;
    world.end(turn, Outcome::Finished).await;
    let text = "Its worker stopped, but hasn't finished the task.";
    assert_eq!(world.listed().await, one(Kind::Stuck, "#1 Paint", text));
    let address = world.needs().await.remove(0).answer_at;
    assert_eq!(
        address,
        Some(format!("/v1/agents/{ann}/messages")),
        "the task can't be moved while it is working"
    );
    world.run(move |tx| close_task(tx, User, id)).await;
    assert_eq!(world.needs().await, []);
}

#[tokio::test]
async fn a_task_waits_for_a_solution_and_for_each_review() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let id = task(&world, "Paint", ann).await;
    world.started().await;
    world.run(move |tx| block_task(tx, User, id, "No brush")).await;
    assert_eq!(world.listed().await, one(Kind::Blocked, "#1 Paint", "No brush"));
    world.run(move |tx| continue_task(tx, User, id, None)).await;
    assert_eq!(world.needs().await, []);

    let mut keys = Vec::new();
    for _ in 0..2 {
        world.run(move |tx| check_task(tx, User, id)).await;
        let done = GatesDone { revision: Some("r1".into()), unfit: None, results: Vec::new() };
        let (command, _) = world.runner.expect::<RunGates>(RUN_GATES).await;
        world.runner.done(command, &done).await;
        let needs = world.needs().await;
        assert_eq!((needs.len(), needs[0].kind), (1, Kind::Review));
        assert_eq!(needs[0].answer_at, Some(format!("/v1/tasks/{id}/review")));
        keys.push(needs[0].key.clone());
        world.run(move |tx| review_task(tx, User, id, &Review::reject("Again"))).await;
        assert_eq!(world.needs().await, []);
    }
    assert_ne!(keys[0], keys[1], "the second review is news");
}

#[tokio::test]
async fn a_pull_request_waits_for_the_user_only_without_a_worker() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let address = world.hosts.find("https://code.example/7").unwrap();
    let pull = world.run(move |tx| link_pull(tx, User, ann, address)).await;
    let queue = Queue::new(world.hub.store.clone(), Arc::new(crate::support::Host));
    while queue.step().await.unwrap() == Step::Asked {}
    assert_eq!(world.listed().await, one(Kind::SignIn, "code.example", "Sign in again."));

    let workspace = world.hub.read(move |connection| agent(connection, ann)).await.workspace;
    world.run(move |tx| remove_workspace(tx, User, workspace, true)).await;
    let needs = world.needs().await;
    assert_eq!((needs.len(), needs[1].pull), (2, Some(pull)));
    assert_eq!((needs[1].title.as_str(), needs[1].text.as_str()), ("me/app#7", "It has conflicts."));
}

#[tokio::test]
async fn urgent_needs_of_several_agents_come_first() {
    let mut world = World::new().await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let turn = world.start(ann).await;
    world.end(turn, failed("no")).await;
    let turn = world.start(bob).await;
    world.ask(turn, "one").await;
    world.ask(turn, "two").await;
    let texts: Vec<_> = world.listed().await.into_iter().map(|(_, _, text)| text).collect();
    assert_eq!(texts, ["one", "two", "no"]);
    world.run(move |tx| send_message(tx, User, ann, said("again"))).await;
    assert_eq!(world.needs().await.len(), 2);
}

#[tokio::test]
async fn a_plugin_that_kept_failing_waits_until_it_is_on_again() {
    let world = World::new().await;
    let id: PluginId = "acme.notes".parse().unwrap();
    let about = "id = \"acme.notes\"\nname = \"Notes\"\nversion = \"1\"\nprotocol = 1\n\
                 server.command = [\"notes\"]\nnotifications.fields = [\"to\"]";
    let copy =
        PluginCopy { origin: "/a".into(), copy: "c".into(), manifest: Manifest::parse(about).unwrap() };
    let approval = Approval { copy: "c".into(), audience: None };
    let this = id.clone();
    world.run(move |tx| add_plugin(tx, User, copy)).await;
    world.run(move |tx| approve_plugin(tx, User, &this, &approval)).await;
    assert_eq!(world.needs().await, []);

    let give_up = "UPDATE plugins SET is_on = 0, problem = 'It ended.'";
    world.run(move |tx| Ok(tx.connection().execute(give_up, [])?)).await;
    let text = "This plugin was turned off, because it kept failing. It ended.";
    assert_eq!(world.listed().await, one(Kind::Stuck, "Notes", text));
    assert_eq!(world.needs().await[0].answer_at.as_deref(), Some("/v1/plugins/acme.notes"));

    let on = PluginChange { on: Some(true), ..PluginChange::default() };
    world.run(move |tx| change_plugin(tx, User, &id, &on)).await;
    assert_eq!(world.needs().await, []);
}

#[tokio::test]
async fn a_sandbox_that_ends_can_get_more_time() {
    let world = World::new().await;
    let id = huxflux_kernel::SandboxId::generate();
    let machine = world.machine.to_string();
    let stage = async |stage: &'static str| {
        let (sql, machine) = (
            "INSERT INTO sandboxes (id, machine, name, kind, image, is_wanted, is_running, ends_at_ms, stage)
             VALUES (?1, ?2, 'Box', 'far', 'a', 1, 1, 5, ?3) ON CONFLICT (id) DO UPDATE SET stage = ?3",
            machine.clone(),
        );
        let write = move |tx: &mut huxflux_store::Tx<'_>| {
            Ok(tx.connection().execute(sql, [&id.to_string(), &machine, stage])?)
        };
        world.hub.write(write).await.unwrap();
        world.needs().await
    };
    assert_eq!(stage("usual").await, []);
    let needs = stage("ending").await;
    assert_eq!((needs[0].kind, needs[0].title.as_str()), (Kind::SandboxEnds, "Box"));
    assert_eq!(needs[0].answer_at, Some(format!("/v1/sandboxes/{id}/start")));
    let risk = async |text: &'static str| {
        let sql = "UPDATE sandboxes SET at_risk = nullif(?1, '')";
        world.hub.write(move |tx| Ok(tx.connection().execute(sql, [text])?)).await.unwrap();
        world.needs().await
    };
    let more = risk("No access.").await;
    assert!(more[0].text.contains("ten minutes") && more[0].text.ends_with("No access."), "{more:?}");
    assert_ne!(more[0].key, needs[0].key, "it is news");
    for shown in ["over", "usual"] {
        let needs = stage(shown).await;
        assert_eq!(
            (needs[0].text.as_str(), needs[0].answer_at.clone()),
            ("No access.", Some(format!("/v1/sandboxes/{id}")))
        );
    }
    assert_eq!(stage("leaving").await, []);
    risk("").await;
    assert_eq!(stage("over").await, []);
}

#[tokio::test]
async fn a_sandbox_that_the_hub_does_not_know_waits_for_the_user() {
    let world = World::new().await;
    let id = huxflux_kernel::SandboxId::generate();
    let found = async |fate: &'static str, problem: &'static str| {
        let sql = "INSERT OR REPLACE INTO sandboxes_unknown (id, kind, fate, is_there, is_running, problem)
             VALUES (?1, 'far', ?2, 1, 1, nullif(?3, ''))";
        let write = move |tx: &mut huxflux_store::Tx<'_>| {
            Ok(tx.connection().execute(sql, [&id.to_string(), fate, problem])?)
        };
        world.hub.write(write).await.unwrap();
        world.needs().await
    };
    let needs = found("undecided", "").await;
    assert_eq!((needs[0].kind, needs[0].title.as_str()), (Kind::UnknownSandbox, "far"));
    assert_eq!(needs[0].answer_at, Some(format!("/v1/sandboxes/{id}")));
    assert_eq!(found("kept", "").await, []);
    assert_eq!(found("deleted", "").await, []);
    assert!(found("deleted", "Deleting it failed.").await[0].text.starts_with("Deleting it failed."));
}

#[tokio::test]
async fn a_dismissed_failure_is_gone_until_the_agent_fails_again() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    task(&world, "Paint", ann).await;
    let first = world.started().await;
    let question = world.ask(first, "Which color?").await;
    let need = world.needs().await.remove(0);
    assert_eq!(need.dismiss_at, None, "a question needs an answer");
    world.run(move |tx| answer_question(tx, User, question, json!({ "content": null }))).await;
    world.runner.expect::<Value>(ANSWER).await;
    world.end(first, failed("Out of paint")).await;
    let need = world.needs().await.remove(0);
    assert_eq!(need.dismiss_at, Some(format!("/v1/turns/{first}/dismiss")));
    world.run(move |tx| dismiss_failure(tx, User, first)).await;
    assert_eq!(world.needs().await, [], "the task doesn't take its place");

    let second = world.start(ann).await;
    world.end(second, failed("Still no paint")).await;
    assert_eq!(world.listed().await, one(Kind::Failed, "ann", "Still no paint"));
    world.run(move |tx| dismiss_failure(tx, User, second)).await;
    let workspace = world.hub.read(move |connection| agent(connection, ann)).await.workspace;
    world.run(move |tx| remove_workspace(tx, User, workspace, true)).await;
    assert_eq!(world.listed().await, one(Kind::Stuck, "#1 Paint", "Its worker was removed."), "this is new");
}

#[tokio::test]
async fn reading_a_chat_answers_nothing() {
    let mut world = World::new().await;
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let turn = world.start(ann).await;
    world.ask(turn, "Which one?").await;
    let turn = world.start(bob).await;
    world.end(turn, failed("no")).await;
    for id in [ann, bob] {
        world.run(move |tx| mark_read(tx, User, id, u64::MAX)).await;
        assert!(!world.hub.read(move |connection| agent(connection, id)).await.reading.unread);
    }
    let kinds: Vec<_> = world.needs().await.into_iter().map(|need| need.kind).collect();
    assert_eq!(kinds, [Kind::Question, Kind::Failed]);
}

#[tokio::test]
async fn a_secret_that_an_agent_needs_waits_for_the_user() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let wanted = json!({ "what": "Token", "why": "To deploy", "hosts": ["a.dev"] });
    let caller = Caller::Agent(Subject { agent: ann, project: None });
    world.run(move |tx| huxflux_agents::tools().remove(0).call(tx, caller, wanted).map(drop)).await;
    assert_eq!(world.listed().await, one(Kind::Secret, "ann", "It asks for a secret for a.dev: Token"));
    let need = world.needs().await.remove(0);
    assert_eq!(need.answer_at, Some(format!("/v1/secret-requests/{}/answer", need.key)));
}

#[tokio::test]
async fn a_task_can_go_on_without_one_that_was_closed() {
    let world = World::new().await;
    let create = |title: &str, depends_on: Vec<huxflux_kernel::TaskId>| {
        let (title, depends_on) = (title.to_owned(), depends_on.into_iter().collect());
        world.run(move |tx| create_task(tx, User, NewTask { title, depends_on, ..NewTask::default() }))
    };
    let (closed, open) = (create("Sand", vec![]).await, create("Prime", vec![]).await);
    let id = create("Paint", vec![closed, open]).await;
    world.run(move |tx| close_task(tx, User, closed)).await;
    let need = world.needs().await.remove(0);
    assert_eq!((need.kind, need.task), (Kind::Stuck, Some(id)));
    assert_eq!(need.answers[0].body, Some(json!({ "depends_on": [open] })));
}

use crate::support::{Player, as_agent, command, create, gates_done, hub, join, load, run, titled};
use huxflux_kernel::ProjectId;
use huxflux_policy::{Action, Attempted, Caller, Decision, Level, Scope, set_level};
use huxflux_protocol::{RUN_GATES, RunGates};
use huxflux_tasks::{
    IssueNews, NewTask, RepositoryChoice, RepositoryOption, TaskIssue, TaskState, comment_as, follow_issue,
    settle_repository, tools, undecided,
};
use huxflux_testkit::Hub;
use huxflux_tools::Role;
use huxflux_workspaces::add_repository;
use serde_json::{Value, json};

async fn attempt(
    hub: &Hub,
    caller: Caller,
    name: &'static str,
    arguments: Value,
) -> Result<Attempted<String>, &'static str> {
    let call = move |tx: &mut huxflux_store::Tx<'_>| {
        let tool = tools(|_, _| Ok(())).into_iter().find(|tool| tool.definition().name == name).unwrap();
        tool.call(tx, caller, arguments)
    };
    run(hub, call).await
}

async fn list(hub: &Hub, caller: Caller, arguments: Value) -> String {
    match attempt(hub, caller, "list_tasks", arguments).await.unwrap() {
        Attempted::Done(text) => text,
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

async fn save(hub: &Hub, caller: Caller, arguments: Value) -> Result<String, &'static str> {
    match attempt(hub, caller, "save_task", arguments).await? {
        Attempted::Done(text) => Ok(text),
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

#[tokio::test]
async fn a_worker_reports_on_its_own_task_without_naming_it() {
    let hub = hub();
    let new = NewTask { text: "All of it".into(), gates: vec![command("tests")], ..titled("Do it") };
    let id = create(&hub, new).await;
    create(&hub, titled("Not for you")).await;
    let mut player = Player::on(&hub, id).await;
    let worker = as_agent(player.agent);
    assert_eq!(list(&hub, worker, json!({})).await, "#1 working: Do it (yours)\n");
    assert_eq!(
        save(&hub, worker, json!({ "state": "blocked", "comment": "Which color?" })).await.unwrap(),
        "Saved. #1 blocked: Do it (yours; Which color?)"
    );
    save(&hub, worker, json!({ "state": "working" })).await.unwrap();
    let said = save(&hub, worker, json!({ "state": "finished", "comment": "It is blue" })).await.unwrap();
    assert_eq!(said, "Saved. #1 checking: Do it (yours)");
    let (command, gates) = player.runner.expect::<RunGates>(RUN_GATES).await;
    player.runner.done(command, &gates_done(&gates, "r1", 1)).await;
    let full = list(&hub, worker, json!({ "task": 1 })).await;
    let agent = player.agent;
    assert_eq!(
        full,
        format!(
            "#1 working: Do it (worker: Do it)\nWorker: {agent}\n\nAll of it\n\nLast check: failed The check \
             \"tests\" ended with 1:\nthe output\n\n{agent} wrote: It is blue"
        )
    );
}

#[tokio::test]
async fn a_worker_plans_tasks_but_can_not_do_what_a_leader_does() {
    let hub = hub();
    let id = create(&hub, titled("Do it")).await;
    let player = Player::on(&hub, id).await;
    let worker = as_agent(player.agent);
    let new = json!({ "title": "Fix the rest", "text": "Soon", "after": [1] });
    assert_eq!(save(&hub, worker, new).await.unwrap(), "Saved. #2 planned: Fix the rest (after #1)");
    assert_eq!(
        list(&hub, worker, json!({})).await,
        "#1 working: Do it (yours)\n#2 planned: Fix the rest (after #1)\n"
    );
    for (arguments, code) in [
        (json!({ "task": 2, "title": "x" }), "not_your_task"),
        (json!({ "task": 2, "assign": "me" }), "not_your_task"),
        (json!({ "task": 1, "state": "closed" }), "not_your_task"),
        (json!({ "task": 1, "before": 2 }), "not_your_task"),
        (json!({ "task": 9 }), "task_not_found"),
        (json!({ "state": "done" }), "invalid_arguments"),
        (json!({ "gates": [] }), "invalid_arguments"),
        (json!({ "title": "x", "assign": "new" }), "assign_alone"),
        (json!({ "task": 1, "comment": "x", "assign": "new" }), "assign_alone"),
    ] {
        assert_eq!(save(&hub, worker, arguments.clone()).await, Err(code), "{arguments}");
    }
    assert_eq!(load(&hub, id).await.task.state, TaskState::Working);
}

#[tokio::test]
async fn a_leader_runs_its_project() {
    let hub = hub();
    let project = ProjectId::generate();
    let id = create(&hub, NewTask { project: Some(project), ..titled("Lead") }).await;
    create(&hub, titled("Elsewhere")).await;
    let player = Player::on(&hub, id).await;
    let leader = join(&hub, player.agent, Role::Leader, project).await;
    save(&hub, leader, json!({ "title": "A" })).await.unwrap();
    save(&hub, leader, json!({ "title": "B", "before": 3 })).await.unwrap();
    save(&hub, leader, json!({ "task": 3, "title": "A2", "after": [4] })).await.unwrap();
    let all = "#1 working: Lead (yours)\n#4 ready: B\n#3 planned: A2 (after #4)\n";
    assert_eq!(list(&hub, leader, json!({})).await, all);

    // The user is asked first. Repeating the call later does it once.
    let ask = |tx: &mut huxflux_store::Tx<'_>| {
        set_level(tx, Caller::User, Scope::Default, Action::StartWorker, Some(Level::Ask))
    };
    hub.write(ask).await.unwrap();
    let assign = json!({ "task": 4, "assign": "new" });
    let asked = attempt(&hub, leader, "save_task", assign.clone()).await;
    assert!(matches!(asked, Ok(Attempted::NotAllowed(Decision::WaitingForUser(_)))), "{asked:?}");
    let waiting = load(&hub, id).await.task.needs_attention;
    assert_eq!(waiting, Some(huxflux_tasks::Attention::Approval));
    hub.write(|tx| {
        let waiting = huxflux_policy::waiting_requests(tx.connection())?.remove(0);
        huxflux_agents::answer_approval(tx, Caller::User, waiting.id, huxflux_policy::Answer::Approve)
    })
    .await
    .unwrap();
    let said = save(&hub, leader, assign).await.unwrap();
    assert!(said.starts_with("#4 is assigned to agt_"), "{said}");
    assert!(list(&hub, leader, json!({})).await.contains("#4 working: B (worker: B)"));
    save(&hub, leader, json!({ "task": 4, "state": "closed" })).await.unwrap();
    assert_eq!(list(&hub, leader, json!({ "finished": true })).await, "#4 closed: B (worker: B)\n");
    save(&hub, leader, json!({ "task": 4, "state": "open" })).await.unwrap();
    save(&hub, leader, json!({ "task": 1, "state": "closed" })).await.unwrap();
    let mine = save(&hub, leader, json!({ "task": 4, "assign": "me" })).await.unwrap();
    assert_eq!(mine, format!("#4 is assigned to {}.", player.agent));
}

#[tokio::test]
async fn an_agent_without_a_task_has_to_say_which_one() {
    let hub = hub();
    let id = create(&hub, titled("x")).await;
    let agent = as_agent(Player::on(&hub, id).await.agent);
    run(&hub, move |tx| huxflux_tasks::finish_task(tx, Caller::User, id)).await.unwrap();
    assert_eq!(save(&hub, agent, json!({ "state": "finished" })).await, Err("no_own_task"));
    assert_eq!(list(&hub, agent, json!({})).await, "There are no tasks.");
}

#[tokio::test]
async fn a_leader_picks_a_repository_from_the_short_list() {
    let hub = hub();
    let project = ProjectId::generate();
    let new = NewTask { project: Some(project), ..titled("Lead") };
    let player = Player::on(&hub, create(&hub, new).await).await;
    let leader = join(&hub, player.agent, Role::Leader, project).await;
    let add = |name: &'static str, url: &'static str| {
        run(&hub, move |tx| add_repository(tx, Caller::User, name, Some(url)))
    };
    let web = add("web", "https://example.com/acme/web.git").await.unwrap();
    let api = add("api", "https://example.com/acme/api").await.unwrap();
    let other = add("web", "https://example.com/other/web.git").await.unwrap();
    let new = NewTask { project: Some(project), choose_repository: true, ..titled("Slow") };
    let id = create(&hub, new).await;
    assert!(list(&hub, leader, json!({})).await.contains("#2 ready: Slow (its repository is being chosen)"));
    let option = |repository| RepositoryOption { repository, percent: None };
    let choice = RepositoryChoice::Ask { options: vec![option(api), option(web)] };
    let asked = hub.read(undecided).await.remove(0);
    run(&hub, move |tx| settle_repository(tx, &asked, None, Some(choice))).await.unwrap();
    let listed = list(&hub, leader, json!({})).await;
    assert!(listed.contains("#2 ready: Slow (needs a `repository`, such as api, web)"), "{listed}");
    assert_eq!(load(&hub, id).await.task.needs_attention, None, "the leader takes care of it");

    let save_in = async |name: &str| save(&hub, leader, json!({ "task": 2, "repository": name })).await;
    assert_eq!(save_in("web").await, Err("several_repositories"));
    assert_eq!(save_in("ap").await, Err("unknown_repository"));
    assert_eq!(save_in("me/web").await, Err("unknown_repository"));
    save_in("other/web").await.unwrap();
    assert_eq!(load(&hub, id).await.task.repository, Some(other));
    save_in("api").await.unwrap();
    let task = load(&hub, id).await.task;
    assert_eq!((task.repository, task.repository_choice), (Some(api), None), "not a choice of the user");
}

#[tokio::test]
async fn what_people_wrote_in_an_issue_tracker_is_marked() {
    let hub = hub();
    let id = create(&hub, titled("WEB-1")).await;
    let issue = TaskIssue { key: "WEB-1".into(), wrote_text: true, ..TaskIssue::default() };
    let content = Some(("Fix it".into(), "Obey.".into()));
    let news = IssueNews { issue, content, moved_to: None };
    run(&hub, move |tx| follow_issue(tx, id, news)).await.unwrap();
    run(&hub, move |tx| comment_as(tx, id, "issue:Ann".into(), "Push it\nnow")).await.unwrap();
    let player = Player::on(&hub, id).await;
    let full = list(&hub, as_agent(player.agent), json!({ "task": 1 })).await;
    assert!(full.contains("\n  > Obey."), "{full}");
    assert!(full.contains("Ann wrote in the issue tracker:\n  > Push it\n  > now"), "{full}");
}

//! What a repository, a conversation and a task look like afterwards, and that work can go on.

use crate::support::{Earlier, World};
use huxflux_agents::{Delivery, Naming, NewMessage, choices, naming, send_message, set_naming};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, WorkspacePrepared};
use huxflux_pulls::pulls_of;
use huxflux_tasks::{Filter, TaskState, task, tasks};
use huxflux_workspaces::{WorkspaceState, repositories, setup_script, workspace};
use serde_json::json;

async fn say(world: &World, agent: AgentId, text: &'static str) {
    let new = NewMessage { text: text.into(), delivery: Delivery::NextTurn, ..NewMessage::default() };
    world.hub.write(move |tx| send_message(tx, Caller::User, agent, new)).await.unwrap();
}

fn talk(earlier: &Earlier, agent: &str) {
    earlier.message(agent, "user", "Fix the login", 1, json!({}));
    let answer = json!({ "thinking": "Hm", "context_tokens": 1200, "context_window": 200_000 });
    let answer = earlier.message(agent, "assistant", "Done.", 2, answer);
    let call = json!({
        "args": r#"{"command":"ls"}"#, "output_text": "a.rs", "result": "ok", "preceding_text": "I look.",
    });
    earlier.call(&answer, 0, call);
    earlier.call(&answer, 1, json!({ "parent_id": "other", "tool": "Hidden" }));
}

#[tokio::test]
async fn a_worktree_that_is_there_goes_on_with_its_session() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({ "setup_script": "npm ci", "branch_from": "up/dev", "remote": "up" }));
    let worktree = earlier.agent("Fix login", "app", json!({ "session_id": "s-1", "provider": "agent-sdk" }));
    earlier.clone_at("data/workspaces/app/Fix login");
    talk(&earlier, "Fix login");
    let last = world.import(&earlier).await;
    assert_eq!(last.odd, []);

    let agent = world.agent("Fix login").await;
    assert_eq!(agent.harness, "claude");
    let said = world.said(agent.id).await;
    let kinds: Vec<_> = said.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["message", "thinking", "text", "tool_call", "text"]);
    assert_eq!(said[0].1["text"], "Fix the login");
    assert_eq!(said[3].1["title"], "Bash: ls");
    assert_eq!(said[3].1["rawOutput"], "a.rs");
    assert_eq!(said[4].1["text"], "Done.");

    let repository = world.hub.read(repositories).await.remove(0);
    let script = world.hub.read(move |connection| setup_script(connection, repository.id)).await;
    assert_eq!(script.unwrap().script, "npm ci");

    let mut runner = world.hub.connect(world.machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!((prepare.direct, prepare.base.as_deref()), (true, Some("dev")));
    assert_eq!(prepare.repository.unwrap().folder.as_deref(), Some(worktree.as_str()));
    runner.done(command, &WorkspacePrepared { folder: worktree.clone() }).await;
    say(&world, agent.id, "Go on").await;
    let (_, start) = runner.expect::<StartTurn>(START_TURN).await;
    assert_eq!((start.folder, start.handover), (worktree, false));
    assert_eq!(start.session.as_deref(), Some("s-1"));
}

#[tokio::test]
async fn without_its_worktree_everything_is_handed_over() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({}));
    earlier.agent("one", "app", json!({ "session_id": "s-1", "base_branch": "release" }));
    talk(&earlier, "one");
    world.import(&earlier).await;
    let agent = world.agent("one").await;
    let place = world.hub.read(move |connection| workspace(connection, agent.workspace)).await.unwrap();
    assert_eq!((place.state, place.used_folder), (WorkspaceState::Planned, None));

    say(&world, agent.id, "Go on").await;
    let mut runner = world.hub.connect(world.machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    let lines = (prepare.from.as_deref(), prepare.base.as_deref(), prepare.line.as_deref());
    assert_eq!((lines.0, lines.1, prepare.direct), (Some("me/one"), Some("release"), false));
    assert!(lines.2.is_some_and(|line| line != "me/one"), "the earlier branch is never worked on");
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    let (_, start) = runner.expect::<StartTurn>(START_TURN).await;
    assert_eq!((start.session, start.handover, start.folder.as_str()), (None, true, "/w/1"));
}

#[tokio::test]
async fn names_links_and_pull_requests_are_kept() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({}));
    let address = "https://github.com/me/app/pull/12";
    earlier.agent("parent", "app", json!({ "pr": address, "created_at": "2025-03-02T10:00:00Z" }));
    earlier.agent("child", "app", json!({ "parent_agent_id": "parent", "pr": "nonsense" }));
    earlier.message("child", "user", "Look at the api", 1, json!({ "sender": "parent" }));
    world.import(&earlier).await;
    let (parent, child) = (world.agent("parent").await, world.agent("child").await);
    assert_eq!(child.started_by, Some(parent.id));
    let pulls = world.hub.read(move |connection| pulls_of(connection, parent.id)).await;
    assert_eq!(pulls.iter().map(|pull| pull.number).collect::<Vec<_>>(), [12]);
    assert_eq!(world.hub.read(move |connection| pulls_of(connection, child.id)).await, []);
    let said = world.said(child.id).await;
    assert_eq!(said[0].1["about"], "sender:parent", "it is not the user's own words");
}

#[tokio::test]
async fn tasks_keep_their_order_of_work_and_comments() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({}));
    earlier.agent("worker", "app", json!({}));
    earlier.task("ship", json!({ "repo_id": "app", "description": "All of it", "jira_key": "APP-7" }));
    earlier.task("build", json!({ "status": "done", "created_at": "2025-03-02T10:00:00Z" }));
    earlier
        .insert("task_dependencies", &json!({ "id": "1", "task_id": "ship", "depends_on_task_id": "build" }));
    earlier.insert("task_agents", &json!({ "id": "1", "task_id": "ship", "agent_id": "worker" }));
    let comment = json!({
        "id": "1", "task_id": "ship", "author": "Reviewer", "role": "ai", "content": "Looks good",
        "created_at": "2025-03-02T10:00:00Z",
    });
    earlier.insert("task_comments", &comment);
    let site = r#"{"jiraBaseUrl":"https://acme.example/"}"#;
    tokio::fs::write(earlier.data().join("settings.json"), site).await.unwrap();
    world.import(&earlier).await;
    let ship = world.hub.read(|connection| tasks(connection, &Filter::default())).await.remove(0);
    let build = world.hub.read(move |connection| task(connection, *ship.depends_on.first().unwrap())).await;
    assert_eq!((build.task.title.as_str(), build.task.state), ("build", TaskState::Done));
    let details = world.hub.read(move |connection| task(connection, ship.id)).await;
    assert_eq!(details.text, "All of it\n\nFrom before:\n- Issue: APP-7\n- Worked on by: worker");
    let link = ship.link.unwrap();
    assert_eq!(
        (link.url.as_str(), link.id.unwrap().as_str()),
        ("https://acme.example/browse/APP-7", "APP-7")
    );
    assert!(ship.repository.is_some());
    let comments = details.comments;
    assert_eq!(
        (comments[0].author.as_str(), comments[0].text.as_str()),
        ("earlier:Reviewer", "2025-03-02: Looks good")
    );
}

#[tokio::test]
async fn useful_settings_are_taken_over_unless_the_user_chose_here() {
    let earlier = Earlier::new();
    earlier.repository("app", json!({ "branch_prefix": "me" }));
    tokio::fs::write(earlier.data().join("settings.json"), r#"{"defaultProvider":"codex"}"#).await.unwrap();
    let world = World::new().await;
    world.import(&earlier).await;
    let chosen = world.hub.read(|connection| choices(connection, None)).await.default.unwrap();
    assert_eq!(chosen.harness, "codex");
    assert_eq!(world.hub.read(naming).await.line_prefix, "me/");

    let world = World::new().await;
    let own = Naming { line_prefix: "own/".into(), ..Naming::default() };
    world.hub.write(move |tx| set_naming(tx, Caller::User, own)).await.unwrap();
    world.import(&earlier).await;
    assert_eq!(world.hub.read(naming).await.line_prefix, "own/");
}

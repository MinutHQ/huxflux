use crate::support::{Team, User, call, merged, run, say, worker};
use huxflux_policy::{Action, Level, Scope, set_level};
use huxflux_projects::tools;
use huxflux_protocol::{STOP_TURN, StopTurn};
use huxflux_tools::Role;
use serde_json::json;

#[tokio::test]
async fn only_leaders_have_the_tools_and_only_their_own_project() {
    let mut team = Team::new(Some(2)).await;
    team.planned("1").await;
    let (hired, _) = team.hire(1).await;
    let stranger = worker(&team.hub, team.machine, None).await;
    for tool in tools() {
        let tool = tool.definition();
        if tool.name == "start_project" {
            assert_eq!(tool.roles, Role::ALL);
            continue;
        }
        assert_eq!(tool.roles, [Role::Leader], "{}", tool.name);
    }
    for name in ["get_project", "start_worker", "message_worker", "stop_worker", "merge", "record_grant"] {
        assert_eq!(call(&team.hub, hired, name, json!({ "message": "x" })).await, "leaders_only", "{name}");
    }
    let said = json!({ "worker": stranger, "message": "Hi" });
    assert_eq!(team.call("message_worker", said).await, "agent_not_found");
    assert_eq!(team.call("stop_worker", json!({ "worker": stranger })).await, "agent_not_found");
}

#[tokio::test]
async fn a_leader_sees_its_project_and_directs_its_workers() {
    let mut team = Team::new(Some(2)).await;
    team.finished("Colors", "r1").await;
    team.merge(merged()).await;
    team.hear(team.leader).await;
    team.planned("Fonts").await;
    let (agent, start) = team.hire(2).await;
    let text = team.call("get_project", json!({})).await;
    assert!(
        text.starts_with(
            "Dark mode (active)\nEverywhere\n\nLimits: 2 workers at once, no limit for tokens. Used: 0 tokens."
        ),
        "{text}"
    );
    assert!(text.contains(&format!("\nWorker {agent} \"")) && text.contains("on #2"), "{text}");
    assert!(text.contains("\nFinished work comes together in "), "{text}");
    team.call("message_worker", json!({ "worker": agent, "message": "Faster" })).await;
    team.call("stop_worker", json!({ "worker": agent })).await;
    loop {
        // The message can come first.
        let sent = team.runner.pending().await;
        assert_ne!(sent.len(), 0);
        if let Some(stop) = sent.iter().find(|command| command.kind == STOP_TURN) {
            let stop: StopTurn = serde_json::from_value(stop.data.clone()).unwrap();
            assert_eq!(stop.turn, start.turn);
            break;
        }
    }
    assert_eq!(team.call("start_worker", json!({ "task": 2, "message": "x" })).await, "task_or_message");
}

#[tokio::test]
async fn permission_needs_the_exact_words_of_the_user() {
    let mut team = Team::new(Some(1)).await;
    let scope = Scope::Project(team.id);
    run(&team.hub, move |tx| set_level(tx, User, scope, Action::MergeMain, Some(Level::IfTold)))
        .await
        .unwrap();
    let grant = |quote: &str| json!({ "action": "merge_main", "quote": quote, "gates": ["tests"] });
    assert_eq!(team.call("record_grant", grant("Merge it")).await, "no_such_words");
    say(&team.hub, User, team.leader, "Fine. Merge it when the tests pass.").await;
    team.hear(team.leader).await;
    assert_eq!(team.call("record_grant", grant(" ")).await, "no_such_words");
    assert_eq!(team.call("record_grant", grant("Merge all")).await, "no_such_words");
    assert_eq!(team.call("record_grant", grant("Merge it when the tests pass")).await, "Saved.");
}

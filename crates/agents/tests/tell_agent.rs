use crate::support::{end, hub, load, next_start, ready_agent, start, working_agent};
use huxflux_agents::{tell_agent, transcript, waiting_messages};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_protocol::{Author, Outcome};
use huxflux_testkit::Hub;
use huxflux_workspaces::remove_workspace;
use serde_json::json;

async fn tell(hub: &Hub, agent: AgentId, text: &'static str) -> bool {
    hub.write(move |tx| tell_agent(tx, agent, "thing:1".into(), text.into())).await.unwrap().is_some()
}

#[tokio::test]
async fn news_waits_for_the_turn_and_is_not_from_the_user() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    assert!(tell(&hub, agent, "news").await);
    assert_eq!(runner.pending().await, []);
    let waiting = hub.read(move |connection| waiting_messages(connection, agent)).await;
    assert_eq!(
        (waiting[0].author.clone(), waiting[0].about.as_deref()),
        (Author::Huxflux {}, Some("thing:1"))
    );

    end(&mut runner, turn, Outcome::Finished).await;
    start(&mut runner, "news").await;
    let entries = hub.read(move |connection| transcript(connection, agent, None, 1)).await;
    let content = json!({ "text": "news", "files": [], "reply_to": null, "tags": [], "author": { "kind": "huxflux" }, "approval": null, "about": "thing:1",
            "command": false });
    assert_eq!(entries[0].content, content);
}

#[tokio::test]
async fn an_agent_that_is_gone_is_not_told() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    assert!(tell(&hub, agent, "news").await);
    next_start(&mut runner).await;
    let workspace = load(&hub, agent).await.workspace;
    hub.write(move |tx| remove_workspace(tx, Caller::User, workspace, true)).await.unwrap();
    assert!(!tell(&hub, agent, "more").await);
}

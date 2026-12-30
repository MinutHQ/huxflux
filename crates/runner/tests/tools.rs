use std::sync::Arc;

use crate::support::{Machine, workspace_of};
use huxflux_agents::is_active;
use huxflux_kernel::AgentId;
use huxflux_runner::Setup;
use huxflux_testkit::Knock;
use huxflux_tools::{Role, Tool, Tools, offer_tools, routes, set_role};
use huxflux_web::Web;
use serde_json::{Value, json};
use tokio::net::TcpListener;

/// A hub that offers one tool to every worker and one more to leaders.
pub(crate) async fn with_tools(quirks: &str, change: impl FnOnce(&mut Setup)) -> Machine {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/mcp", listener.local_addr().unwrap());
    let machine = Machine::start(quirks, |setup| {
        setup.tools_url = Some(url);
        change(setup);
    })
    .await;
    let tools: Vec<Box<dyn Tool>> = vec![
        Box::new(Knock { name: "knock", roles: vec![Role::Worker, Role::Leader] }),
        Box::new(Knock { name: "ring", roles: vec![Role::Leader] }),
    ];
    let tools = Arc::new(Tools::new(tools, is_active).unwrap());
    let offered = Arc::clone(&tools);
    machine.hub.write(move |tx| offer_tools(tx, &offered)).await.unwrap();
    let app = routes(tools).with_state(Web::new(machine.hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    machine
}

async fn become_role(machine: &Machine, agent: AgentId, role: Role) {
    machine.hub.write(move |tx| set_role(tx, agent, role, None)).await.unwrap();
}

/// The token that the program has now.
async fn token(machine: &Machine, agent: AgentId) -> String {
    let file = machine.files.path().join("token");
    machine.say(agent, &format!("keep-token {}", file.display())).await;
    assert_eq!(machine.outcome(agent).await.0, "finished");
    tokio::fs::read_to_string(file).await.unwrap()
}

#[tokio::test]
async fn an_agent_without_tools_is_not_told_about_the_hub() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "tools").await;
    machine.until_texts(agent, &["tools", "none"]).await;
}

#[tokio::test]
async fn a_program_keeps_its_token_until_its_tools_change() {
    let machine = with_tools("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "tools").await;
    machine.until_texts(agent, &["tools", "knock"]).await;
    machine.outcome(agent).await;
    let first = token(&machine, agent).await;
    assert_eq!(token(&machine, agent).await, first, "the same program");

    become_role(&machine, agent, Role::Leader).await;
    machine.say(agent, "tools").await;
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.last().unwrap(), "knock,ring");
    assert_ne!(token(&machine, agent).await, first, "a new program has a new token");
}

#[tokio::test]
async fn the_user_hears_that_an_agent_cannot_use_tools() {
    let machine = with_tools("no-mcp", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "tools").await;
    let notice = "Fake can't use the tools of Huxflux: `hux` is missing on this machine.";
    machine.until_texts(agent, &["tools", notice, "none"]).await;
    machine.say(agent, "say x").await;
    machine.until_texts(agent, &["tools", notice, "none", "say x", "x"]).await;
}

#[tokio::test]
async fn a_token_that_the_agent_repeats_is_hidden() {
    let machine = with_tools("", |_| {}).await;
    let agent = machine.agent().await;
    let token = token(&machine, agent).await;
    machine.say(agent, "token\ncrash-with-token").await;
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.last().unwrap(), "(hidden)");
    let sql = "SELECT failure_message FROM agents_turns WHERE state = 'failed'";
    let read = move |connection: &rusqlite::Connection| Ok(connection.query_row(sql, [], |row| row.get(0))?);
    let reason: String = machine.hub.read(read).await;
    assert!(reason.contains("(hidden)") && !reason.contains(&token), "{reason}");
}

/// The fake agent repeats all that it was given: at the start, and with this message.
async fn everything(machine: &Machine, agent: AgentId) -> Value {
    machine.say(agent, "everything").await;
    machine.outcome(agent).await;
    serde_json::from_str(machine.texts(agent).await.last().unwrap()).unwrap()
}

/// Anything more costs every user tokens, and anything that varies there makes the model read all of it again.
#[tokio::test]
async fn a_conversation_starts_with_nothing_but_its_folders_the_tools_and_the_users_words() {
    let mut machine = with_tools("", |_| {}).await;
    let agent = machine.agent().await;
    let first = everything(&machine, agent).await;
    let server = json!({
        "type": "http",
        "name": "huxflux",
        "url": machine.setup.tools_url,
        "headers": [{ "name": "Authorization", "value": "Bearer (hidden)" }],
    });
    let workspace = workspace_of(&machine, agent).await;
    let files = machine.setup.home.join("files").join(workspace.id.to_string());
    let start = json!({ "cwd": workspace.folder, "mcpServers": [server], "additionalDirectories": [files] });
    let words = json!([{ "type": "text", "text": "everything" }]);
    assert_eq!(first, json!([start, words]));
    assert_eq!(everything(&machine, agent).await, first, "later messages have no more");

    machine.restart().await;
    let mut resumed = start;
    resumed["sessionId"] = "ses-1".into();
    assert_eq!(everything(&machine, agent).await, json!([resumed, words]), "nor has a new program");
}

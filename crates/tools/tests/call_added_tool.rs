use std::sync::Arc;

use crate::support::{added, hub, knock, never, token_for};
use huxflux_kernel::{AgentId, Result, Token};
use huxflux_policy::{
    Action, Answer, Attempted, Caller, Decision, Level, Scope, answer_request, set_level, waiting_requests,
};
use huxflux_testkit::Hub;
use huxflux_tools::{AddedCall, Audience, Role, Tools, add_tools, call_added_tool};
use serde_json::{Value, json};

async fn call(
    hub: &Hub,
    tools: &Arc<Tools>,
    token: &Token,
    name: &'static str,
    arguments: Value,
) -> Result<Attempted<AddedCall>, &'static str> {
    let (tools, token) = (Arc::clone(tools), token.clone());
    let called = hub.write(move |tx| call_added_tool(tx, &tools, token.reveal(), name, arguments)).await;
    called.map_err(|error| error.code())
}

#[tokio::test]
async fn a_call_is_passed_on_with_the_agent_that_the_hub_knows() {
    let (hub, tools) = (hub(), knock(&Role::ALL));
    let agent = AgentId::generate();
    let token = token_for(&hub, agent).await;
    let leaders = Audience { leaders_only: true, project: None };
    hub.write(move |tx| {
        add_tools(tx, "acme.notes", &[added("notes_add")], Audience::default())?;
        add_tools(tx, "acme.lead", &[added("lead_add")], leaders)
    })
    .await
    .unwrap();

    let arguments = json!({ "agent": "someone else" });
    let Ok(Attempted::Done(done)) = call(&hub, &tools, &token, "notes_add", arguments.clone()).await else {
        panic!("it should be allowed");
    };
    assert_eq!((done.source.as_str(), done.agent.agent, &done.arguments), ("acme.notes", agent, &arguments));
    for name in ["lead_add", "nothing"] {
        assert_eq!(call(&hub, &tools, &token, name, json!({})).await, Err("unknown_tool"), "{name}");
    }
    assert_eq!(call(&hub, &tools, &token, "notes_add", json!([])).await, Err("invalid_arguments"));
    let ended = Arc::new(Tools::new(vec![], never).unwrap());
    assert_eq!(call(&hub, &ended, &token, "notes_add", json!({})).await, Err("unknown_agent"));
}

#[tokio::test]
async fn an_approval_covers_one_call_with_the_same_arguments() {
    let (hub, tools) = (hub(), knock(&Role::ALL));
    let token = token_for(&hub, AgentId::generate()).await;
    hub.write(|tx| {
        add_tools(tx, "acme.notes", &[added("notes_add")], Audience::default())?;
        set_level(tx, Caller::User, Scope::Default, Action::UsePlugin, Some(Level::Ask))
    })
    .await
    .unwrap();
    let ask = async |text: &str| call(&hub, &tools, &token, "notes_add", json!({ "text": text })).await;
    assert!(matches!(ask("a").await, Ok(Attempted::NotAllowed(Decision::WaitingForUser(_)))));
    let request = hub.read(waiting_requests).await.remove(0);
    assert_eq!(request.summary, r#"Use notes_add with {"text":"a"}"#);
    hub.write(move |tx| answer_request(tx, Caller::User, request.id, Answer::Approve)).await.unwrap();

    assert!(matches!(ask("b").await, Ok(Attempted::NotAllowed(_))), "something else");
    assert!(matches!(ask("a").await, Ok(Attempted::Done(_))));
    assert!(matches!(ask("a").await, Ok(Attempted::NotAllowed(_))), "only once");
}

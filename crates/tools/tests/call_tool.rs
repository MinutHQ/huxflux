#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use std::sync::Arc;

use huxflux_kernel::{AgentId, Token};
use huxflux_policy::{Answer, Attempted, Caller, Decision, answer_request};
use huxflux_testkit::Knock;
use huxflux_tools::{Role, Tool, Tools};
use support::{call, hub, knock, never, token_for};

#[tokio::test]
async fn a_tool_acts_as_the_agent_of_the_token_and_only_with_permission() {
    let (hub, tools) = (hub(), knock(&[Role::Worker]));
    let (agent, other) = (AgentId::generate(), AgentId::generate());
    let (token, others) = (token_for(&hub, agent).await, token_for(&hub, other).await);

    let Ok(Attempted::NotAllowed(Decision::WaitingForUser(id))) = call(&hub, &tools, &token, "a").await
    else {
        panic!("the user should be asked");
    };
    assert_eq!(hub.events_about("door").await, [""; 0]);
    let again = call(&hub, &tools, &token, "a").await;
    assert_eq!(again, Ok(Attempted::NotAllowed(Decision::WaitingForUser(id))), "asked once");
    hub.write(move |tx| answer_request(tx, Caller::User, id, Answer::Approve)).await.unwrap();

    assert!(matches!(call(&hub, &tools, &others, "a").await, Ok(Attempted::NotAllowed(_))));
    assert!(matches!(call(&hub, &tools, &token, "b").await, Ok(Attempted::NotAllowed(_))));
    assert_eq!(call(&hub, &tools, &token, "a").await, Ok(Attempted::Done(format!("{agent} knocked at a"))));
    assert_eq!(hub.events_about("door").await, ["door.knocked"]);
    assert!(matches!(call(&hub, &tools, &token, "a").await, Ok(Attempted::NotAllowed(_))), "only once");
}

#[tokio::test]
async fn a_tool_that_fails_leaves_nothing_behind() {
    let (hub, tools) = (hub(), knock(&[Role::Worker]));
    let token = token_for(&hub, AgentId::generate()).await;
    let Ok(Attempted::NotAllowed(Decision::WaitingForUser(id))) = call(&hub, &tools, &token, "broken").await
    else {
        panic!("the user should be asked");
    };
    hub.write(move |tx| answer_request(tx, Caller::User, id, Answer::Approve)).await.unwrap();
    for _ in 0..2 {
        assert_eq!(call(&hub, &tools, &token, "broken").await, Err("door_broken"), "still approved");
    }
    assert_eq!(hub.events_about("door").await, [""; 0]);
}

#[tokio::test]
async fn a_token_ends_with_its_agent() {
    let hub = hub();
    let token = token_for(&hub, AgentId::generate()).await;
    let tools: Vec<Box<dyn Tool>> = vec![Box::new(Knock { name: "knock", roles: vec![Role::Worker] })];
    let ended = Arc::new(Tools::new(tools, never).unwrap());
    assert_eq!(call(&hub, &ended, &token, "a").await, Err("unknown_agent"));
    let unknown = Token::generate("agent").unwrap();
    assert_eq!(call(&hub, &knock(&[Role::Worker]), &unknown, "a").await, Err("unknown_agent"));
}

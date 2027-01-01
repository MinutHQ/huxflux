use std::sync::Arc;

use crate::support::{always, call, hub, knock, never, token_for};
use huxflux_kernel::{AgentId, Result, Token};
use huxflux_policy::{Answer, Attempted, Caller, Decision, answer_request};
use huxflux_store::Tx;
use huxflux_testkit::Knock;
use huxflux_tools::{Definition, Role, Tool, Tools};
use serde_json::Value;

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

struct Hidden(Knock);

impl Tool for Hidden {
    fn definition(&self) -> Definition {
        self.0.definition()
    }

    fn is_listed(&self) -> bool {
        false
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        self.0.call(tx, caller, arguments)
    }
}

#[tokio::test]
async fn a_tool_that_agents_are_not_told_about_has_the_same_rules() {
    let hub = hub();
    let token = token_for(&hub, AgentId::generate()).await;
    let hidden = Hidden(Knock { name: "knock", roles: vec![Role::Worker] });
    let tools = Arc::new(Tools::new(vec![Box::new(hidden) as Box<dyn Tool>], always).unwrap());
    assert_eq!(tools.definitions(Role::Worker).count(), 0);
    assert!(matches!(call(&hub, &tools, &token, "a").await, Ok(Attempted::NotAllowed(_))));
    let stranger = Token::generate("agent").unwrap();
    assert!(call(&hub, &tools, &stranger, "a").await.is_err());
}

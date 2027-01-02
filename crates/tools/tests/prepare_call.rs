use std::sync::Arc;

use crate::support::{always, hub, never, token_for};
use async_trait::async_trait;
use huxflux_kernel::{AgentId, Result};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::{Store, Tx};
use huxflux_tools::{Definition, Role, Tool, Tools, prepare_call};
use serde_json::{Value, json};

struct Fetch;

#[async_trait]
impl Tool for Fetch {
    fn definition(&self) -> Definition {
        Definition {
            name: "fetch".into(),
            description: "Fetches something.".into(),
            input: json!({ "type": "object" }),
            roles: vec![Role::Leader],
        }
    }

    async fn before_call(&self, _: &Store, caller: Caller, arguments: Value) -> Result<Value> {
        Ok(json!({ "for": caller.name(), "asked": arguments }))
    }

    fn call(&self, _: &mut Tx<'_>, _: Caller, arguments: Value) -> Result<Attempted<String>> {
        Ok(Attempted::Done(arguments.to_string()))
    }
}

#[tokio::test]
async fn a_tool_can_get_something_first_but_only_for_those_who_may_call_it() {
    let hub = hub();
    let agent = AgentId::generate();
    let token = token_for(&hub, agent).await;
    let tools = |is_active| Arc::new(Tools::new(vec![Box::new(Fetch) as Box<dyn Tool>], is_active).unwrap());
    let prepare = async |tools: &Arc<Tools>| {
        let prepared = prepare_call(&hub.store, tools, token.reveal(), "fetch", json!({ "a": 1 })).await;
        prepared.map_err(|error| error.code())
    };
    assert_eq!(prepare(&tools(always)).await, Err("unknown_tool"), "it is only for leaders");
    hub.write(move |tx| huxflux_tools::set_role(tx, agent, Role::Leader, None)).await.unwrap();
    assert_eq!(prepare(&tools(never)).await, Err("unknown_agent"));
    let expected = json!({ "for": agent.to_string(), "asked": { "a": 1 } });
    assert_eq!(prepare(&tools(always)).await, Ok(expected));
}

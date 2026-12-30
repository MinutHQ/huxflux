use std::sync::Arc;

use huxflux_kernel::{AgentId, MachineId, Result, Token};
use huxflux_machines::Listener;
use huxflux_policy::Attempted;
use huxflux_protocol::RunnerEvent;
use huxflux_store::Tx;
use huxflux_testkit::{Hub, Knock};
use huxflux_tools::{AddedTool, Role, Tool, Tools, call_tool, save_token};
use rusqlite::Connection;
use serde_json::json;

struct Nothing;

impl Listener for Nothing {
    fn received(&self, _: &mut Tx<'_>, _: MachineId, _: &RunnerEvent) -> Result<()> {
        Ok(())
    }
}

pub(crate) fn hub() -> Hub {
    let migrations = [huxflux_policy::MIGRATIONS, huxflux_tools::MIGRATIONS];
    huxflux_testkit::hub(&migrations, Nothing)
}

#[expect(clippy::unnecessary_wraps, reason = "it stands in for one that can fail")]
pub(crate) fn always(_: &Connection, _: AgentId) -> Result<bool> {
    Ok(true)
}

#[expect(clippy::unnecessary_wraps, reason = "it stands in for one that can fail")]
pub(crate) fn never(_: &Connection, _: AgentId) -> Result<bool> {
    Ok(false)
}

pub(crate) fn knock(roles: &[Role]) -> Arc<Tools> {
    named("knock", roles)
}

pub(crate) fn added(name: &str) -> AddedTool {
    AddedTool { name: name.into(), description: "Helps.".into(), input: json!({ "type": "object" }) }
}

pub(crate) fn named(name: &'static str, roles: &[Role]) -> Arc<Tools> {
    let tools: Vec<Box<dyn Tool>> = vec![Box::new(Knock { name, roles: roles.to_vec() })];
    Arc::new(Tools::new(tools, always).unwrap())
}

pub(crate) fn own(roles: &[Role]) -> Tools {
    Tools::new(vec![Box::new(Knock { name: "knock", roles: roles.to_vec() })], always).unwrap()
}

pub(crate) async fn token_for(hub: &Hub, agent: AgentId) -> Token {
    let token = Token::generate("agent").unwrap();
    let hash = token.hash();
    hub.write(move |tx| save_token(tx, agent, &hash)).await.unwrap();
    token
}

pub(crate) async fn call(
    hub: &Hub,
    tools: &Arc<Tools>,
    token: &Token,
    at: &str,
) -> Result<Attempted<String>, &'static str> {
    let (tools, token, arguments) = (Arc::clone(tools), token.clone(), json!({ "at": at }));
    let called = hub.write(move |tx| call_tool(tx, &tools, token.reveal(), "knock", arguments)).await;
    called.map_err(|error| error.code())
}

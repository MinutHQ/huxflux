use huxflux_kernel::{Error, Result};
use huxflux_policy::{Action, Attempt, Attempted, Caller, Decision, authorize};
use huxflux_store::Tx;
use serde_json::Value;

use crate::{
    tools_added::{AddedCall, target},
    tools_queries::authenticate,
    tools_registry::Tools,
    tools_store,
};

/// Only decides whether the agent may do it, and uses up its approval. The caller then passes the call on.
pub fn call_added_tool(
    tx: &mut Tx<'_>,
    tools: &Tools,
    token: &str,
    name: &str,
    arguments: Value,
) -> Result<Attempted<AddedCall>> {
    let identity = authenticate(tx.connection(), tools, token)?;
    let agent = identity.subject;
    let mut known = tools_store::added(tx.connection(), identity.role, agent.project)?.into_iter();
    // A tool that the agent wasn't given is as unknown as one that doesn't exist.
    let unknown = || Error::not_found("unknown_tool", format!("There is no tool called {name}."));
    let (source, _) = known.find(|(_, tool)| tool.name == name).ok_or_else(unknown)?;
    if !arguments.is_object() {
        return Err(Error::invalid("invalid_arguments", "The arguments must be an object."));
    }
    let (target, summary) = target(name, &arguments)?;
    let attempt = Attempt { action: Action::UsePlugin, target, summary, passed_gates: Vec::new() };
    let decision = authorize(tx, Caller::Agent(agent), attempt)?;
    if decision != Decision::Allowed {
        return Ok(Attempted::NotAllowed(decision));
    }
    Ok(Attempted::Done(AddedCall { source, name: name.into(), arguments, agent }))
}

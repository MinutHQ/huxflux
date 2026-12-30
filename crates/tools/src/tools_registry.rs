use std::collections::BTreeMap;

use async_trait::async_trait;
use huxflux_kernel::{AgentId, Error, Result};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::{Store, Tx};
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    tools_model::{Definition, Role},
    tools_store,
};

/// Lets agents use one command of a feature.
#[async_trait]
pub trait Tool: Send + Sync + 'static {
    fn definition(&self) -> Definition;

    /// Gets what the call needs from elsewhere, such as files from the agent's machine. What this returns replaces the
    /// arguments. Nothing may change here, because the token is checked again only for `call`.
    async fn before_call(&self, _store: &Store, _caller: Caller, arguments: Value) -> Result<Value> {
        Ok(arguments)
    }

    /// The command gets `caller` and asks `authorize`, as for every other way to reach it. Who is calling is never
    /// taken from `arguments`, which the agent wrote. An error undoes everything, and its text goes to the agent.
    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>>;
}

/// Whether an agent may still act. Asked at every call, so nobody has to remember to end a token.
pub type IsActive = fn(&Connection, AgentId) -> Result<bool>;

/// All tools of this hub.
pub struct Tools {
    tools: BTreeMap<String, (Definition, Box<dyn Tool>)>,
    pub(crate) is_active: IsActive,
}

impl Tools {
    pub fn new(tools: Vec<Box<dyn Tool>>, is_active: IsActive) -> Result<Self> {
        let mut known = BTreeMap::new();
        for tool in tools {
            let definition = tool.definition();
            definition.check()?;
            let name = definition.name.clone();
            if known.insert(name.clone(), (definition, tool)).is_some() {
                return Err(Error::conflict("tool_twice", format!("There are two tools called {name}.")));
            }
        }
        Ok(Self { tools: known, is_active })
    }

    /// Always in the same order, or the agent's prompt cache would be lost.
    pub fn definitions(&self, role: Role) -> impl Iterator<Item = &Definition> {
        self.tools.values().map(|(definition, _)| definition).filter(move |tool| tool.roles.contains(&role))
    }

    /// One that is off is unknown too.
    pub(crate) fn usable(&self, connection: &Connection, role: Role, name: &str) -> Result<&dyn Tool> {
        if tools_store::is_off(connection, name)? { Err(unknown(name)) } else { self.find(role, name) }
    }

    /// A tool of another role is as unknown as one that doesn't exist.
    pub(crate) fn find(&self, role: Role, name: &str) -> Result<&dyn Tool> {
        let known = self.tools.get(name).filter(|(definition, _)| definition.roles.contains(&role));
        known.map(|(_, tool)| tool.as_ref()).ok_or_else(|| unknown(name))
    }
}

fn unknown(name: &str) -> Error {
    Error::not_found("unknown_tool", format!("There is no tool called {name}."))
}

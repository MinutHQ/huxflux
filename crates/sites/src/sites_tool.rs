//! How an agent's machine asks for the agent. The command decides what is allowed, not this.

use huxflux_kernel::{Error, Result};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_tools::{Definition, Role, Tool};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::use_site::use_site;

pub fn tools() -> Vec<Box<dyn Tool>> {
    vec![Box::new(UseSite)]
}

struct UseSite;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    site: Option<String>,
}

impl Tool for UseSite {
    fn definition(&self) -> Definition {
        Definition {
            name: huxflux_protocol::USE_SITE.into(),
            description: "What the agent may use in the user's Chrome.".into(),
            input: json!({ "type": "object", "properties": { "site": { "type": "string" } } }),
            roles: Role::ALL.into(),
        }
    }

    /// The runner calls it before each command in the browser, which is all that the agent knows.
    fn is_listed(&self) -> bool {
        false
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let Wanted { site } = Wanted::deserialize(arguments)
            .map_err(|error| Error::invalid("invalid_arguments", error.to_string()))?;
        Ok(match use_site(tx, caller, site.as_deref())? {
            Attempted::Done(permit) => Attempted::Done(serde_json::to_string(&permit)?),
            Attempted::NotAllowed(decision) => Attempted::NotAllowed(decision),
        })
    }
}

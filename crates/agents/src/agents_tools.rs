use huxflux_kernel::{Error, Result};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_tools::{Definition, Role, Tool};
use serde_json::{Value, json};

use crate::commands::ask_for_secret::ask_for_secret;

pub fn tools() -> Vec<Box<dyn Tool>> {
    vec![Box::new(AskForSecret)]
}

struct AskForSecret;

impl Tool for AskForSecret {
    fn definition(&self) -> Definition {
        let text = json!({ "type": "string" });
        let about = |description: &str| json!({ "type": "string", "description": description });
        Definition {
            name: "ask_for_secret".into(),
            description: "Asks the user for a password, token or key, in a form that you don't see. Never ask for one \
                          in a message. It's added to your encrypted requests to `hosts`. Only if a program has to \
                          read it, give a `variable` and no hosts. A message tells you once it's ready."
                .into(),
            input: json!({ "type": "object", "required": ["what", "why"], "properties": {
                "what": about("Such as: Deploy token"),
                "why": text,
                "hosts": { "type": "array", "items": text },
                "user": about("If it's a password"),
                "header": about("If it isn't `Authorization: Bearer`"),
                "variable": text,
            }}),
            roles: Role::ALL.into(),
        }
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let asked = serde_json::from_value(arguments)
            .map_err(|error| Error::invalid("invalid_arguments", error.to_string()))?;
        ask_for_secret(tx, caller, asked)?;
        let text = "The user has been asked, and you will get a message with the answer. Until then, do something \
                    else or end your turn.";
        Ok(Attempted::Done(text.into()))
    }
}

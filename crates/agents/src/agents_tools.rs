use huxflux_kernel::{Error, Result};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_tools::{Definition, Role, Tool};
use serde_json::{Value, json};

use crate::commands::{ask_for_secret::ask_for_secret, react::react};

pub fn tools() -> Vec<Box<dyn Tool>> {
    vec![Box::new(AskForSecret), Box::new(React)]
}

struct AskForSecret;

impl Tool for AskForSecret {
    fn definition(&self) -> Definition {
        let text = json!({ "type": "string" });
        let about = |description: &str| json!({ "type": "string", "description": description });
        Definition {
            name: "ask_for_secret".into(),
            description: "Asks the user for a password, token or key, in a form. Never ask for one \
                          in a message. It's added to your encrypted requests to `hosts`. If a program has to read it, give a `variable` and no hosts. A message tells you once it's ready."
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

struct React;

impl Tool for React {
    fn definition(&self) -> Definition {
        let text = json!({ "type": "string" });
        Definition {
            name: "react".into(),
            description:
                "Puts an emoji on the user's newest message, or on the one with these `words`. Never instead of an answer."
                    .into(),
            input: json!({ "type": "object", "required": ["emoji"], "properties": {
                "emoji": text, "words": text, "remove": { "type": "boolean" },
            }}),
            roles: Role::ALL.into(),
        }
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let new = serde_json::from_value(arguments)
            .map_err(|error| Error::invalid("invalid_arguments", error.to_string()))?;
        react(tx, caller, &new)?;
        Ok(Attempted::Done("Done.".into()))
    }
}

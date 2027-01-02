use huxflux_kernel::{Error, Result};
use huxflux_policy::{Action, Attempt, Attempted, Caller, Decision, authorize};
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::{Definition, Role, Tool};
use serde_json::{Value, json};

/// A tool that needs permission, and leaves an event behind when it is done.
pub struct Knock {
    pub name: &'static str,
    pub roles: Vec<Role>,
}

impl Tool for Knock {
    fn definition(&self) -> Definition {
        Definition {
            name: self.name.into(),
            description: "Knocks at a door.".into(),
            input: json!({ "type": "object", "properties": { "at": { "type": "string" } } }),
            roles: self.roles.clone(),
        }
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let at = arguments.get("at").and_then(Value::as_str).unwrap_or("nothing").to_owned();
        let attempt = Attempt {
            action: Action::StartProject,
            target: at.clone(),
            summary: format!("Knock at {at}."),
            passed_gates: vec![],
        };
        let decision = authorize(tx, caller, attempt)?;
        if decision != Decision::Allowed {
            return Ok(Attempted::NotAllowed(decision));
        }
        let actor = Some(caller.name());
        tx.publish(NewEvent { topic: "door".into(), kind: "door.knocked".into(), actor, data: json!(at) })?;
        if at == "broken" {
            return Err(Error::conflict("door_broken", "The door is broken."));
        }
        Ok(Attempted::Done(format!("{} knocked at {at}", caller.name())))
    }
}
